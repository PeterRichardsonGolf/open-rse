//! A mission's briefing as the launcher's BRIEFING tab shows it: the same `.brf` file, string table keys, brief
//! texts, pictures, voices, objectives and intel files the in-game BRIEFING and INTEL pages read
//! (`shell::brief_pages`), and what the tab keeps of a visit (the brief and the intel category picked, the
//! pictures' places in their lists).

use std::collections::HashMap;
use std::path::PathBuf;

use crate::datapath::DataPath;
use crate::mission::Difficulty;
use crate::shell::assets::BITMAP_DIRS;
use crate::shell::brief_pages::{parse_brf, role_key, stem, Intel, View, CATEGORIES, TICK};
use crate::shell::debrief::after_first_word;

/// A text box stops reading its file once it holds this many wrapped rows
pub const ROW_LIMIT: usize = 1000;
/// A text box reads its file a line at a time into a buffer this many bytes long (its last byte ends the string)
pub const LINE_READ: usize = 0x800;
/// A tab in a text box pads to the next stop of this many columns
const TAB_STOP: usize = 4;
/// The help files the two sub-pages open (BRIEFING, INTEL)
pub const HELP_FILES: [&str; 2] = ["PMBriefingHelp1.txt", "PMIntelHelp1.txt"];
/// The help line's words of each sub-page, a `%s` for the brief's or the category's word
const HELP_KEYS: [&str; 2] = ["PMBW_HELPTIP", "PMIW_HELPTIP"];

/// One brief as the tab lists it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BriefView {
    /// Its row's words: the brief's name, or its role's word when it has none
    pub label: String,
    /// The title over the brief's text: the role's word of the brief's place, whatever its name
    pub title: String,
    /// The role's word under the name, only where the brief has a role and it differs from the name
    pub role: Option<String>,
    /// The portrait, a bitmap name without extension
    pub portrait: String,
    pub text: String,
    /// The voice file, when the brief names one that is there
    pub audio: Option<PathBuf>,
}

/// What the tab shows of a mission's briefing and intel
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Briefing {
    /// The texts of the four keys: name, location, date, time
    pub keys_text: [String; 4],
    /// The name's text after its first word (the mission's code)
    pub op_name: String,
    /// The mission pictures, bitmap names without extension
    pub pictures: Vec<String>,
    /// The briefs in the order the page stands them: briefs 1 to n top down, then brief 0 (MISSION ORDERS)
    pub briefs: Vec<BriefView>,
    pub recon: Vec<String>,
    pub weather: Vec<String>,
    pub forecast: Vec<String>,
    /// The objectives of the chosen difficulty, as the string table words them
    pub objectives: Vec<String>,
    pub intel: Intel,
    /// The help line's words of BRIEFING and of INTEL, `%s` where the brief's or category's word goes
    pub help: [String; 2],
    /// The four intel categories' words (people, organizations, newswire, miscellaneous)
    pub categories: [String; 4],
}

impl Briefing {
    /// The help line of sub-page `page` (0 BRIEFING, 1 INTEL) for the brief or category picked
    pub fn help_line(&self, page: usize, sel: &Selection) -> String {
        let word = match page {
            0 => self.briefs.get(sel.brief).map(|b| b.label.as_str()),
            _ => self.categories.get(sel.category).map(String::as_str),
        };
        word.map(|w| self.help[page.min(1)].replacen("%s", w, 1)).unwrap_or_default()
    }
}

/// The briefing of `mission` (a mission file's name without extension), or None when it has no `.brf`. The
/// objectives are `difficulty`'s; `campaign_earlier` are the intel files of the campaign's missions before this one,
/// in the campaign's order (none for a custom mission).
pub fn load(dp: &DataPath, strings: &HashMap<String, String>, mission: &str, difficulty: Difficulty, campaign_earlier: &[String]) -> Option<Briefing> {
    let path = dp.find_in(&["text/briefing"], mission, "brf")?;
    let brf = parse_brf(&String::from_utf8_lossy(&std::fs::read(path).ok()?))?;
    let say = |k: &str| strings.get(k).cloned().unwrap_or_default();
    let view = |i: usize| {
        let b = &brf.briefs[i];
        let role = role_key(i).map(say);
        let label = if b.name.is_empty() { role.clone().unwrap_or_default() } else { b.name.clone() };
        BriefView {
            title: role.clone().unwrap_or_default(),
            role: role.filter(|r| *r != label),
            label,
            portrait: stem(&b.picture),
            text: read_text(dp, "text/briefing/english", &b.text),
            audio: (!b.audio.is_empty()).then(|| crate::langpath::find_with(&format!("sound/english/{}", b.audio), |r| dp.find(r))).flatten(),
        }
    };
    // Briefs 1 to n top down, then brief 0 under them
    let n = brf.briefs.len();
    let briefs = (1..n).chain((n > 0).then_some(0)).map(view).collect();
    let keys_text = brf.keys.clone().map(|k| say(&k));
    Some(Briefing {
        op_name: after_first_word(&keys_text[0]).to_string(),
        keys_text,
        pictures: brf.pictures.iter().map(|p| stem(p)).collect(),
        briefs,
        recon: brf.recon.iter().map(|p| stem(p)).collect(),
        weather: brf.weather.iter().map(|p| stem(p)).collect(),
        forecast: brf.forecast.iter().map(|p| stem(p)).collect(),
        objectives: objectives(dp, strings, &brf.objectives, difficulty),
        intel: intel(dp, mission, campaign_earlier),
        help: HELP_KEYS.map(say),
        categories: CATEGORIES.map(say),
    })
}

/// The objectives of the mission file `file` (the `.brf`'s objective file) at `difficulty`: the conditions of its
/// difficulty's victory conditions whose goal type is PRIMARY_GOAL or ADDITIONAL_GOAL and whose description is not
/// empty, as the string table words them (the key itself when the table has no words for it, as the in-game pages)
fn objectives(dp: &DataPath, strings: &HashMap<String, String>, file: &str, difficulty: Difficulty) -> Vec<String> {
    let name = std::path::Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if name.is_empty() {
        return Vec::new();
    }
    dp.roots.iter()
        .find_map(|r| crate::util::find_path(r, "mission").and_then(|d| crate::mission::named_in(&d, &name, difficulty)))
        .and_then(|m| crate::mission::conditions(&m).ok())
        .map(|v| v.conds.iter().filter(|c| c.listed && !c.description.is_empty()).map(|c| strings.get(&c.description).cloned().unwrap_or_else(|| c.description.clone())).collect())
        .unwrap_or_default()
}

/// The intel INTEL lists: the mission's own `.int`, then the earlier campaign missions' from the newest down (empty
/// names left out), then `common.int`
fn intel(dp: &DataPath, mission: &str, earlier: &[String]) -> Intel {
    let read = |name: &str| {
        let stem = std::path::Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        dp.find_in(&["text/intel"], &stem, "int").and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    let before: Vec<String> = earlier.iter().rev().filter(|n| !n.is_empty()).filter_map(|n| read(n)).collect();
    let before: Vec<&str> = before.iter().map(String::as_str).collect();
    Intel::from_chain(read(mission).as_deref(), &before, read("common").as_deref())
}

/// The rows of a text as its box holds them: each line of the file wrapped by `wrap` (an empty line a row of its
/// own), read line by line until the box holds `ROW_LIMIT` rows
pub fn rows_to_limit(text: &str, mut wrap: impl FnMut(&str) -> Vec<String>) -> Vec<String> {
    let mut rows = Vec::new();
    for line in text.replace('\r', "").split('\n') {
        // A line longer than the read's buffer comes in pieces, each read only while the box is under its limit
        let chars: Vec<char> = line.chars().collect();
        let pieces: Vec<String> = if chars.is_empty() { vec![String::new()] } else { chars.chunks(LINE_READ - 1).map(|c| c.iter().collect()).collect() };
        for piece in pieces {
            if rows.len() >= ROW_LIMIT {
                return rows;
            }
            let wrapped = wrap(&tabs_to_stops(&piece));
            if wrapped.is_empty() {
                rows.push(String::new());
            } else {
                rows.extend(wrapped);
            }
        }
    }
    rows
}

/// A line with each tab padded with spaces to the next `TAB_STOP` column
fn tabs_to_stops(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut col = 0;
    for c in line.chars() {
        if c == '\t' {
            let pad = TAB_STOP - col % TAB_STOP;
            out.extend(std::iter::repeat_n(' ', pad));
            col += pad;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// What a visit to the tab keeps: the brief shown (its place in `Briefing::briefs`), whether BRIEFING has been
/// shown yet for this mission, and INTEL's category and entry
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub brief: usize,
    pub seen: bool,
    pub category: usize,
    pub entry: usize,
}

impl Selection {
    /// BRIEFING shown: the first time, brief 1 when there are two or more briefs, else brief 0; later, the last pick
    pub fn first_show(&mut self, _b: &Briefing) {
        if self.seen {
            return;
        }
        self.seen = true;
        // `briefs` stands brief 1 first when there are two or more, and brief 0 first when it is the only one
        self.brief = 0;
    }

    /// INTEL's category `cat` chosen: its first entry is picked. A category with no entries cannot be chosen (false)
    pub fn choose_category(&mut self, b: &Briefing, cat: usize) -> bool {
        if b.intel.cats.get(cat).is_none_or(|c| c.is_empty()) {
            return false;
        }
        self.category = cat;
        self.entry = 0;
        true
    }

    /// The briefing read again (another mission or difficulty): BRIEFING's first show comes again, and the intel
    /// category is kept only for the same mission
    pub fn reload(&mut self, same_mission: bool) {
        self.seen = false;
        self.entry = 0;
        if !same_mission {
            self.category = 0;
        }
    }
}

/// The four pictures' places in their lists (mission pictures, recon globe, weather map, forecast icon) and when
/// they step next: the in-game pages' own
pub type Cycle = View;

impl View {
    /// At `now` (seconds), when the step is due: every list with pictures (`counts`, in the slots' order) steps to its
    /// next place, wrapping; the step after comes `TICK` later. The places start at 1 and step before use, so the
    /// first shown of three is the third, of two the first.
    pub fn tick(&mut self, now: f32, counts: [usize; 4]) {
        if now < self.next {
            return;
        }
        self.next = now + TICK;
        for (slot, n) in counts.into_iter().enumerate() {
            if n > 0 {
                self.idx[slot] = (self.idx[slot] + 1) % n;
                self.pics[slot].since = now;
            }
        }
    }
}

/// An intel entry's text, as a file of the data path in the language in use (empty when it is not there)
pub fn intel_text(dp: &DataPath, file: &str) -> String {
    read_text(dp, "text/intel/english", file)
}

/// A text file of `dir` (an `english` folder, looked for in the language in use's first), trimmed; empty when it is
/// not there
fn read_text(dp: &DataPath, dir: &str, file: &str) -> String {
    (!file.is_empty())
        .then(|| crate::langpath::find_with(&format!("{dir}/{file}"), |r| dp.find(r)))
        .flatten()
        .and_then(|p| std::fs::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).trim().to_string())
        .unwrap_or_default()
}

/// A bitmap of the game's picture folders as RGBA8 (every pixel solid), with its width and height
pub fn picture_rgba(dp: &DataPath, name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let path = dp.find_in(&BITMAP_DIRS, name, "rsb")?;
    let rsb = crate::rsb::read(&path).ok()?;
    let mut px = rsb.to_rgba8_palette_solid();
    if px.len() != rsb.size() * 4 {
        return None;
    }
    // The launcher shows each picture whole, on its own: no see-through parts
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    Some((rsb.width, rsb.height, px))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> (tempfile::TempDir, DataPath) {
        let dir = tempfile::tempdir().unwrap();
        let dp = DataPath::plain(dir.path());
        (dir, dp)
    }

    fn write(dp: &DataPath, rel: &str, bytes: &[u8]) {
        let p = dp.roots[0].join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    fn strings() -> HashMap<String, String> {
        [
            ("MSN_TST", "M09 Paper Lantern"),
            ("LOC_TST", "Norhaven, Westmark"),
            ("DATE_TST", "01.02.03"),
            ("TIME_TST", "0900"),
            ("PMBW_MISSION_ORDERS", "MISSION ORDERS"),
            ("PMBW_CONTROL", "CONTROL"),
            ("PMBW_COMMANDER", "COMMANDER"),
            ("PMBW_ADVISOR_1", "ADVISOR 1"),
            ("PMBW_ADVISOR_2", "ADVISOR 2"),
            ("PMBW_HELPTIP", "DISPLAY %s BRIEFING"),
            ("PMIW_HELPTIP", "DISPLAY %s INTEL"),
            ("PMIW_PEOPLE", "PEOPLE"),
            ("PMIW_ORGANIZATIONS", "ORGANIZATIONS"),
            ("PMIW_NEWSWIRE", "NEWSWIRE"),
            ("PMIW_MISCELLANEOUS", "MISCELLANEOUS"),
            ("VC_PRIMARY", "Free the guests"),
            ("VC_ADDITIONAL", "Find the ledger"),
            ("VC_EASY", "Easy goal"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    /// A `.brf` with `briefs` (name, picture, text, audio), two mission pictures, one recon picture, `weather`
    /// weather maps and one forecast icon
    fn brf(briefs: &[(&str, &str, &str, &str)], weather: usize) -> String {
        let mut t = String::from("MSN_TST\nLOC_TST\nDATE_TST\nTIME_TST\n\n2 // pictures\n\"tst_pic1.bmp\"\n\"tst_pic2.bmp\"\n\"TST_ASL.asl\"\n");
        t += &format!("{}\n", briefs.len());
        for (n, p, x, a) in briefs {
            t += &format!("\"{n}\" \"{p}\" \"{x}\" \"{a}\"\n");
        }
        t += "1\n\"tst_recon.bmp\"\n";
        t += &format!("{weather}\n");
        for k in 0..weather {
            t += &format!("\"w{k}.bmp\"\n");
        }
        t += "1\n\"fc.bmp\"\n";
        t
    }

    fn three_briefs(dp: &DataPath) {
        write(dp, "text/briefing/TST_ASL.brf", brf(&[("", "mo.bmp", "orders.txt", "mo.wav"), ("", "na.bmp", "control.txt", "na.wav"), ("Ann Ward", "jc.bmp", "clark.txt", "")], 2).as_bytes());
        write(dp, "text/briefing/english/orders.txt", b"Hold the gate.\r\n");
        write(dp, "text/briefing/english/control.txt", b"They are on the roof.");
        write(dp, "sound/english/mo.wav", b"RIFF");
    }

    fn labels(b: &Briefing) -> Vec<&str> {
        b.briefs.iter().map(|v| v.label.as_str()).collect()
    }

    #[test]
    fn briefs_1_to_n_then_mission_orders_last() {
        let (_d, dp) = data();
        three_briefs(&dp);
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).expect("a briefing");
        assert_eq!(labels(&b), ["CONTROL", "Ann Ward", "MISSION ORDERS"]);
        assert_eq!(b.briefs[2].text, "Hold the gate.");
        assert_eq!(b.briefs[0].text, "They are on the roof.");
        assert_eq!(b.briefs[0].portrait, "na");
        // A voice that is there is found in the language's folder; one that is not, or none, is no voice
        assert_eq!(b.briefs[2].audio, Some(dp.roots[0].join("sound/english/mo.wav")));
        assert_eq!(b.briefs[0].audio, None);
        assert_eq!(b.briefs[1].audio, None);
        assert_eq!(b.keys_text, ["M09 Paper Lantern", "Norhaven, Westmark", "01.02.03", "0900"]);
        assert_eq!(b.pictures, ["tst_pic1", "tst_pic2"]);
        assert_eq!(b.recon, ["tst_recon"]);
        assert_eq!(b.forecast, ["fc"]);
        assert_eq!(b.weather, ["w0", "w1"]);
    }

    #[test]
    fn a_mission_with_no_brf_shows_none() {
        let (_d, dp) = data();
        assert_eq!(load(&dp, &HashMap::new(), "NOPE_ASL", Difficulty::Medium, &[]), None);
    }

    #[test]
    fn op_name_drops_the_code() {
        let (_d, dp) = data();
        three_briefs(&dp);
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        assert_eq!(b.op_name, "Paper Lantern");
    }

    #[test]
    fn first_show_picks_brief_1_when_two_or_more_else_0() {
        let (_d, dp) = data();
        three_briefs(&dp);
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        let mut s = Selection { brief: 2, ..Selection::default() };
        s.first_show(&b);
        assert!(s.seen);
        assert_eq!(b.briefs[s.brief].label, "CONTROL", "brief 1 first");
        // Later shows keep the last pick
        s.brief = 2;
        s.first_show(&b);
        assert_eq!(b.briefs[s.brief].label, "MISSION ORDERS");
    }

    #[test]
    fn a_one_brief_training_brf_selects_brief_0() {
        // A training course's .brf lists one brief whose name, picture and text are all empty
        let (_d, dp) = data();
        write(&dp, "text/briefing/m00_x.brf", b"MSN_X\nLOC\nDATE\nTIME\n1\n\"x.bmp\"\n\"m00_x.mis\"\n1\n\"\" \"\" \"\" \"\"\n1\n\"r.bmp\"\n0\n0\n");
        let b = load(&dp, &strings(), "m00_x", Difficulty::Medium, &[]).unwrap();
        assert_eq!(labels(&b), ["MISSION ORDERS"]);
        let mut s = Selection { brief: 3, ..Selection::default() };
        s.first_show(&b);
        assert_eq!((s.brief, s.seen), (0, true));
        assert!(b.weather.is_empty() && b.forecast.is_empty());
    }

    #[test]
    fn briefs_3_and_4_take_the_advisor_role_words() {
        let (_d, dp) = data();
        write(&dp, "text/briefing/TST_ASL.brf", brf(&[("", "", "", ""), ("", "", "", ""), ("Ann Ward", "", "", ""), ("", "", "", ""), ("", "", "", "")], 0).as_bytes());
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        assert_eq!(labels(&b), ["CONTROL", "Ann Ward", "ADVISOR 1", "ADVISOR 2", "MISSION ORDERS"]);
        // The role word stands under the name only where it differs from it
        let roles: Vec<Option<&str>> = b.briefs.iter().map(|v| v.role.as_deref()).collect();
        assert_eq!(roles, [None, Some("COMMANDER"), None, None, None]);
    }

    #[test]
    fn a_brf_with_eleven_briefs_keeps_ten() {
        let (_d, dp) = data();
        let names: Vec<String> = (0..11).map(|k| format!("B{k}")).collect();
        let briefs: Vec<(&str, &str, &str, &str)> = names.iter().map(|n| (n.as_str(), "", "", "")).collect();
        write(&dp, "text/briefing/TST_ASL.brf", brf(&briefs, 1).as_bytes());
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        assert_eq!(labels(&b), ["B1", "B2", "B3", "B4", "B5", "B6", "B7", "B8", "B9", "B0"]);
        // What follows the briefs is still read
        assert_eq!(b.weather, ["w0"]);
    }

    #[test]
    fn the_help_line_names_the_selected_brief() {
        let (_d, dp) = data();
        three_briefs(&dp);
        write(&dp, "text/intel/TST_ASL.int", b"1\nINTEL_P \"p.txt\" \"p.bmp\"\n0\n0\n1\nINTEL_M \"m.txt\" \"m.bmp\"\n");
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        let mut s = Selection::default();
        s.first_show(&b);
        assert_eq!(b.help_line(0, &s), "DISPLAY CONTROL BRIEFING");
        s.brief = 1;
        assert_eq!(b.help_line(0, &s), "DISPLAY Ann Ward BRIEFING");
        s.brief = 2;
        assert_eq!(b.help_line(0, &s), "DISPLAY MISSION ORDERS BRIEFING");
        assert!(s.choose_category(&b, 3));
        assert_eq!(b.help_line(1, &s), "DISPLAY MISCELLANEOUS INTEL");
    }

    #[test]
    fn the_objectives_are_the_difficultys_primary_and_additional_goals() {
        let (_d, dp) = data();
        three_briefs(&dp);
        write(&dp, "mission/TST_ASLMed.mdf", b"\"VicCond_TST_Med.txt\"\t// victory conditions\r\nBeginTeams\r\nEndTeams\r\n");
        write(&dp, "mission/TST_ASLEasy.mdf", b"\"VicCond_TST_Easy.txt\"\t// victory conditions\r\nBeginTeams\r\nEndTeams\r\n");
        write(&dp, "mission/VicCond_TST_Med.txt", b"HUMAN_CLASS_CONDITION HOSTAGES\r\nDESCRIPTION VC_PRIMARY\r\nGOAL_TYPE PRIMARY_GOAL\r\nNUMBER ALL\r\nRESULT PARTIAL_SUCCESS\r\n\
HUMAN_CLASS_CONDITION TERRORISTS\r\nDESCRIPTION VC_NOT_A_GOAL\r\nGOAL_TYPE NOT_GOAL\r\nHAS_BEEN_KILLED 1\r\nNUMBER ALL\r\nRESULT NO_RESULT\r\n\
HUMAN_CLASS_CONDITION TERRORISTS\r\nDESCRIPTION VC_ADDITIONAL\r\nGOAL_TYPE ADDITIONAL_GOAL\r\nNUMBER 1\r\nRESULT NO_RESULT\r\n\
HUMAN_CLASS_CONDITION TEAM_MEMBERS\r\nGOAL_TYPE ADDITIONAL_GOAL\r\nNUMBER ALL\r\nRESULT NO_RESULT\r\n");
        write(&dp, "mission/VicCond_TST_Easy.txt", b"HUMAN_CLASS_CONDITION TERRORISTS\r\nDESCRIPTION VC_EASY\r\nGOAL_TYPE PRIMARY_GOAL\r\nHAS_BEEN_KILLED 1\r\nNUMBER ALL\r\nRESULT SUCCESS\r\n");
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        assert_eq!(b.objectives, ["Free the guests", "Find the ledger"]);
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Easy, &[]).unwrap();
        assert_eq!(b.objectives, ["Easy goal"]);
    }

    fn intel_files(dp: &DataPath) {
        write(dp, "text/intel/TST_ASL.int", b"1\nINTEL_OWN_P \"own_p.txt\" \"own_p.bmp\"\n0\n0\n0\n");
        write(dp, "text/intel/E1.int", b"1\nINTEL_E1_P \"e1.txt\" \"e1.bmp\"\n0\n0\n0\n");
        write(dp, "text/intel/E2.int", b"1\nINTEL_E2_P \"e2.txt\" \"e2.bmp\"\n0\n0\n0\n");
        write(dp, "text/intel/common.int", b"1\nINTEL_COMMON_P \"c.txt\" \"c.bmp\"\n1\nINTEL_COMMON_O \"o.txt\" \"o.bmp\"\n0\n0\n");
    }

    fn heads(b: &Briefing, cat: usize) -> Vec<&str> {
        b.intel.cats[cat].iter().map(|e| e.header.as_str()).collect()
    }

    #[test]
    fn intel_lists_this_then_earlier_then_common_and_marks_the_first_files_new() {
        let (_d, dp) = data();
        three_briefs(&dp);
        intel_files(&dp);
        // The campaign's earlier missions in its order (an empty name skipped): the newest of them comes first
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &["E1.int".to_string(), String::new(), "E2.int".to_string()]).unwrap();
        assert_eq!(heads(&b, 0), ["INTEL_OWN_P", "INTEL_E2_P", "INTEL_E1_P", "INTEL_COMMON_P"]);
        assert_eq!(heads(&b, 1), ["INTEL_COMMON_O"]);
        assert_eq!(b.intel.new, [1, 0, 0, 0]);
        assert_eq!(b.categories, ["PEOPLE", "ORGANIZATIONS", "NEWSWIRE", "MISCELLANEOUS"]);
    }

    #[test]
    fn a_custom_mission_lists_only_its_own_and_common_intel() {
        let (_d, dp) = data();
        three_briefs(&dp);
        intel_files(&dp);
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        assert_eq!(heads(&b, 0), ["INTEL_OWN_P", "INTEL_COMMON_P"]);
    }

    #[test]
    fn an_intel_entrys_text_is_read_from_the_language_folder() {
        let (_d, dp) = data();
        write(&dp, "text/intel/english/own_p.txt", b"A man.\r\n");
        assert_eq!(intel_text(&dp, "own_p.txt"), "A man.");
        assert_eq!(intel_text(&dp, "missing.txt"), "");
    }

    #[test]
    fn an_empty_category_cannot_be_chosen() {
        let (_d, dp) = data();
        three_briefs(&dp);
        intel_files(&dp);
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        let mut s = Selection { category: 1, entry: 0, ..Selection::default() };
        assert!(!s.choose_category(&b, 2), "NEWSWIRE has no entries");
        assert!(!s.choose_category(&b, 7), "no such category");
        assert_eq!((s.category, s.entry), (1, 0), "nothing changes");
        s.entry = 3;
        assert!(s.choose_category(&b, 0));
        assert_eq!((s.category, s.entry), (0, 0), "its first entry");
    }

    #[test]
    fn a_new_mission_shows_its_first_brief_and_people_and_a_new_difficulty_keeps_the_category() {
        let mut s = Selection { brief: 2, seen: true, category: 3, entry: 1 };
        s.reload(true);
        assert_eq!(s, Selection { brief: 2, seen: false, category: 3, entry: 0 });
        s = Selection { brief: 2, seen: true, category: 3, entry: 1 };
        s.reload(false);
        assert_eq!(s, Selection { brief: 2, seen: false, category: 0, entry: 0 });
    }

    #[test]
    fn a_text_stops_at_1000_wrapped_rows() {
        // One row a line: the box stops at the limit
        let text: String = (0..1200).map(|k| format!("line {k}\n")).collect();
        let rows = rows_to_limit(&text, |l| vec![l.to_string()]);
        assert_eq!(rows.len(), ROW_LIMIT);
        assert_eq!(rows[ROW_LIMIT - 1], "line 999");
        // The limit is checked before each line: a line that starts under it is read whole
        let text: String = (0..1200).map(|k| format!("{k}\n")).collect();
        let rows = rows_to_limit(&text, |l| if l == "999" { vec!["a".into(), "b".into(), "c".into()] } else { vec![l.to_string()] });
        assert_eq!(rows.len(), ROW_LIMIT + 2);
        // A short text shows whole, an empty line a row of its own
        assert_eq!(rows_to_limit("a\n\nb", |l| if l.is_empty() { Vec::new() } else { vec![l.to_string()] }), ["a", "", "b"]);
    }

    #[test]
    fn weather_with_two_maps_shows_the_first_first() {
        let mut c = Cycle::default();
        c.tick(0.0, [2, 1, 2, 3]);
        assert_eq!(c.idx, [0, 0, 0, 2], "start at 1, step before use: of three the third comes first");
        // Nothing steps before the tick is due
        c.tick(TICK - 0.1, [2, 1, 2, 3]);
        assert_eq!(c.idx, [0, 0, 0, 2]);
        c.tick(TICK, [2, 1, 2, 3]);
        assert_eq!(c.idx, [1, 0, 1, 0]);
        // A list with nothing in it does not step (INTEL has no mission pictures)
        let mut c = Cycle::default();
        c.tick(0.0, [0, 0, 0, 0]);
        assert_eq!(c.idx, [1, 1, 1, 1]);
    }

    #[test]
    fn the_list_picture_is_the_missions_own() {
        let (_d, dp) = data();
        // A 2x1 version-1 RSB, 5/6/5 bits: one white pixel, one pure red
        let mut rsb = Vec::new();
        for v in [1u32, 2, 1, 5, 6, 5, 0] {
            rsb.extend_from_slice(&v.to_le_bytes());
        }
        rsb.extend_from_slice(&0xffffu16.to_le_bytes());
        rsb.extend_from_slice(&0xf800u16.to_le_bytes());
        write(&dp, "shell/briefing/tst_pic1.rsb", &rsb);
        let (w, h, px) = picture_rgba(&dp, "tst_pic1").expect("the picture");
        assert_eq!((w, h), (2, 1));
        assert_eq!(px, vec![255, 255, 255, 255, 255, 0, 0, 255]);
        assert_eq!(picture_rgba(&dp, "missing"), None);
    }

    #[test]
    fn the_title_is_the_role_word_by_place_even_with_a_name() {
        let (_d, dp) = data();
        three_briefs(&dp);
        let b = load(&dp, &strings(), "TST_ASL", Difficulty::Medium, &[]).unwrap();
        let titles: Vec<&str> = b.briefs.iter().map(|v| v.title.as_str()).collect();
        assert_eq!(titles, ["CONTROL", "COMMANDER", "MISSION ORDERS"], "the button keeps the name, the title is the place's role");
        assert_eq!(b.briefs[1].label, "Ann Ward");
    }

    #[test]
    fn a_long_line_is_read_in_fgets_pieces_and_tabs_pad_to_four_column_stops() {
        let one = |l: &str| vec![l.to_string()];
        // A line longer than a read is read in pieces of the read's size less its end byte
        let long = "a".repeat(3000);
        let rows = rows_to_limit(&long, one);
        assert_eq!(rows.iter().map(String::len).collect::<Vec<_>>(), [LINE_READ - 1, 3000 - (LINE_READ - 1)]);
        // The row limit is checked before each piece: the piece that starts under it is read, the next is not
        let text = format!("{}{long}", "x\n".repeat(ROW_LIMIT - 1));
        let rows = rows_to_limit(&text, one);
        assert_eq!(rows.len(), ROW_LIMIT);
        assert_eq!(rows[ROW_LIMIT - 1].len(), LINE_READ - 1);
        // A tab pads to the next 4-column stop
        assert_eq!(rows_to_limit("a\tb\nabcd\tx\n\tz", one), ["a   b", "abcd    x", "    z"]);
    }
}
