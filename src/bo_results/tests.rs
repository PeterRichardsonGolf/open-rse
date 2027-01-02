use super::*;
use crate::shell::debrief::Operative;
use std::time::{Duration, SystemTime};

fn record() -> Debrief {
    Debrief {
        outcome: Outcome::Success,
        picture: None,
        objectives: Vec::new(),
        mission: "Assault".into(),
        location: "Caracas, Venezuela".into(),
        date: "05.26.04 0600".into(),
        elapsed: "0:04:04".into(),
        team: vec![
            Operative { name: "Santiago Arnavisca".into(), team: 1, kills: 1, hit_ratio: 100.0, fired: 2, ..Default::default() },
            Operative { name: "Jos\u{e9}".into(), team: 0, health: Health::Incapacitated, kills: 2, hit_ratio: 300.0 / 19.0, fired: 19, taken: 3, ..Default::default() },
        ],
        in_game: false,
        shown: true,
        seed: 0,
    }
}

fn words() -> Words {
    Words { title: "RESULTS".into(), labels: ["MISSION".into(), "LOCATION".into(), "DATE".into(), "ELAPSED TIME".into()], difficulty: 0 }
}

#[test]
fn the_whole_file_byte_for_byte() {
    let want: &[u8] = b"'TYPE' 'RESULTS'\r\n\r\n'DIFFICULTY' 'EASY'\r\n\r\n'MISSION' 'Assault'\r\n'LOCATION' 'Caracas, Venezuela'\r\n'DATE' '05.26.04 0600'\r\n'ELAPSED TIME' '0:04:04'\r\n\r\n\
'INDEX' '0'\r\n'TEAM INDEX' '1'\r\n'HEALTH STATE' '0'\r\n'PLAYER NAME' 'Santiago Arnavisca'\r\n'NUMBER OF KILLS' '1'\r\n'HIT PERCENTAGE' '100'\r\n'NUMBER ROUNDS FIRED' '2'\r\n'NUMBER ROUNDS TAKEN' '0'\r\n'WON MISSION' '1'\r\n\r\n\
'INDEX' '1'\r\n'TEAM INDEX' '0'\r\n'HEALTH STATE' '2'\r\n'PLAYER NAME' 'Jos\xe9'\r\n'NUMBER OF KILLS' '2'\r\n'HIT PERCENTAGE' '15'\r\n'NUMBER ROUNDS FIRED' '19'\r\n'NUMBER ROUNDS TAKEN' '3'\r\n'WON MISSION' '1'\r\n\r\n";
    assert_eq!(String::from_utf8_lossy(&contents(&record(), &words())), String::from_utf8_lossy(want));
    assert_eq!(contents(&record(), &words()), want);
}

#[test]
fn a_lost_mission_at_hard_says_so() {
    let mut d = record();
    d.outcome = Outcome::Aborted;
    d.team[0].health = Health::Wounded;
    d.team[1].health = Health::Dead;
    d.team[0].fired = 0;
    d.team[0].hit_ratio = 0.0;
    let text = String::from_utf8_lossy(&contents(&d, &Words { difficulty: 2, ..words() })).into_owned();
    assert!(text.contains("'DIFFICULTY' 'HARD'\r\n"));
    assert!(text.contains("'HEALTH STATE' '1'\r\n") && text.contains("'HEALTH STATE' '3'\r\n"));
    assert!(text.contains("'HIT PERCENTAGE' '0'\r\n'NUMBER ROUNDS FIRED' '0'"));
    assert!(text.contains("'WON MISSION' '0'") && !text.contains("'WON MISSION' '1'"));
}

fn made(dir: &Path, n: u32, age: u64) {
    let f = std::fs::File::create(dir.join(format!("BOResults{n}.log"))).unwrap();
    f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 - age)).unwrap();
}

#[test]
fn the_number_is_the_first_free_else_the_oldest() {
    let dir = tempfile::tempdir().unwrap();
    let name = |most| next_path(dir.path(), most).file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(name(RESULT_FILES), "BOResults0.log", "with none there");
    for n in 0..3 {
        made(dir.path(), n, 10);
    }
    assert_eq!(name(RESULT_FILES), "BOResults3.log", "with three there");
    for n in 3..10 {
        made(dir.path(), n, 10);
    }
    assert_eq!(name(RESULT_FILES), "BOResults0.log", "of equal times the lowest number");
    made(dir.path(), 7, 500);
    made(dir.path(), 8, 200);
    assert_eq!(name(RESULT_FILES), "BOResults7.log", "with ten there, the one written longest ago");
    assert_eq!(name(0), "BOResults0.log");
}

#[test]
fn a_file_is_written_anew_and_one_that_cannot_be_opened_is_named() {
    let dir = tempfile::tempdir().unwrap();
    for n in 0..10 {
        made(dir.path(), n, 10);
    }
    std::fs::write(dir.path().join("BOResults4.log"), vec![b'x'; 5000]).unwrap();
    std::fs::File::options().write(true).open(dir.path().join("BOResults4.log")).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
    let path = write(dir.path(), &record(), &words()).unwrap();
    assert_eq!(path, dir.path().join("BOResults4.log"));
    assert_eq!(std::fs::read(&path).unwrap(), contents(&record(), &words()), "emptied and written anew");
    // A folder that cannot be made: there is a file where it should be
    let missing = dir.path().join("BOResults0.log/such");
    assert_eq!(write(&missing, &record(), &words()).unwrap_err().0, missing.join("BOResults0.log"));
}

#[test]
fn a_folder_that_is_not_there_yet_is_made() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("fresh").join("data");
    assert_eq!(write(&at, &record(), &words()).map_err(|e| e.1.to_string()), Ok(at.join("BOResults0.log")));
}
