//! The results file of a single mission as the original writes it each time its results window opens
//! outside a game: `BOResults<n>.log`, a label and a value a line. rr writes its own into rr's data
//! folder, not into the game's.

use std::path::{Path, PathBuf};

use crate::shell::debrief::{Debrief, Health, Outcome};

/// How many results files are kept before the oldest is written over: the original's start value
pub const RESULT_FILES: u32 = 10;

/// The words the file takes from outside the results' record
#[derive(Clone, Debug, Default)]
pub struct Words {
    /// The results window's title, and its labels for the mission, location, date and elapsed time
    pub title: String,
    pub labels: [String; 4],
    /// 0 easy, 1 medium, 2 hard
    pub difficulty: usize,
}

/// The difficulty's name as the file has it, in English whatever the game's language
const DIFFICULTY: [&str; 3] = ["EASY", "MEDIUM", "HARD"];

/// A line, `'LABEL' 'value'`. The text is written as the game's own files hold it, one byte a letter; a letter
/// that has no byte is a '?'
fn line(out: &mut Vec<u8>, label: &str, value: &str) {
    let text = format!("'{label}' '{value}'\r\n");
    out.extend(text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')));
}

/// The whole file's bytes: the head, then each man of the results, with CR LF line ends
pub fn contents(d: &Debrief, w: &Words) -> Vec<u8> {
    let out = &mut Vec::new();
    line(out, "TYPE", &w.title);
    out.extend_from_slice(b"\r\n");
    line(out, "DIFFICULTY", DIFFICULTY[w.difficulty.min(2)]);
    out.extend_from_slice(b"\r\n");
    for (label, value) in w.labels.iter().zip([&d.mission, &d.location, &d.date, &d.elapsed]) {
        line(out, label, value);
    }
    out.extend_from_slice(b"\r\n");
    let won = u8::from(d.outcome == Outcome::Success).to_string();
    for (n, man) in d.team.iter().enumerate() {
        let health = match man.health {
            Health::Whole => "0",
            Health::Wounded => "1",
            Health::Incapacitated => "2",
            Health::Dead => "3",
        };
        line(out, "INDEX", &n.to_string());
        line(out, "TEAM INDEX", &man.team.to_string());
        line(out, "HEALTH STATE", health);
        line(out, "PLAYER NAME", &man.name);
        line(out, "NUMBER OF KILLS", &man.kills.to_string());
        // Cut off to a whole number
        line(out, "HIT PERCENTAGE", &(man.hit_ratio as u32).to_string());
        line(out, "NUMBER ROUNDS FIRED", &man.fired.to_string());
        line(out, "NUMBER ROUNDS TAKEN", &man.taken.to_string());
        line(out, "WON MISSION", &won);
        out.extend_from_slice(b"\r\n");
    }
    std::mem::take(out)
}

/// The file the next results go to: the first of the `most` that is not there, else the one
/// written longest ago (of equal times the lowest number)
pub fn next_path(dir: &Path, most: u32) -> PathBuf {
    let path = |n: u32| dir.join(format!("BOResults{n}.log"));
    let mut oldest = (None, 0);
    for n in 0..most {
        let Ok(meta) = std::fs::metadata(path(n)) else { return path(n) };
        let written = meta.modified().ok();
        if oldest.0.is_none() || written < oldest.0 {
            oldest = (written, n);
        }
    }
    path(oldest.1)
}

/// Writes the results to their file in `dir`, made or emptied; the error names the file
pub fn write(dir: &Path, d: &Debrief, w: &Words) -> Result<PathBuf, (PathBuf, std::io::Error)> {
    let path = next_path(dir, RESULT_FILES);
    match std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, contents(d, w))) {
        Ok(()) => Ok(path),
        Err(e) => Err((path, e)),
    }
}

#[cfg(test)]
mod tests;
