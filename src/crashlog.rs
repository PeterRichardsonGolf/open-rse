//! The game's crashes, kept in the data folder (`crash.log`), so that one the player saw but whose
//! message went nowhere (a game started from a shortcut has no terminal) can be read afterwards.
//!
//! A panic still prints to stderr as before; the hook then appends the panic's message, where it
//! happened, the thread, a backtrace and the build to the file. A game that ends for another
//! reason the player would take for a crash (it could not start again for the next test scene)
//! is noted there too, by `note`.

use std::io::Write;
use std::path::{Path, PathBuf};

/// The file's name, in the data folder
pub const FILE: &str = "crash.log";
/// Past this size the file keeps only its newest half, cut at an entry's start
pub const MAX_BYTES: usize = 256 << 10;
/// Each entry begins with a line that starts with this and says `UTC, build`
const MARK: &str = "##### rr ";

/// The build that is running
pub fn build() -> &'static str {
    option_env!("GIT_HASH").unwrap_or("unknown")
}

/// Where the log is kept: `rogue-reborn/crash.log` under `$XDG_DATA_HOME`, or `~/.local/share`
pub fn path() -> Option<PathBuf> {
    crate::testrun::data_dir().map(|d| d.join(FILE))
}

/// One entry of the log
pub fn entry(stamp: &str, build: &str, pid: u32, what: &str, location: Option<&str>, thread: Option<&str>, backtrace: &str) -> String {
    let mut out = format!("{MARK}{stamp} UTC, build {build}, pid {pid}\n{what}\n");
    if let Some(at) = location {
        out.push_str(&format!("at {at}"));
        if let Some(thread) = thread {
            out.push_str(&format!(" (thread {thread})"));
        }
        out.push('\n');
    }
    let backtrace = backtrace.trim_end();
    if !backtrace.is_empty() {
        out.push_str("backtrace:\n");
        out.push_str(backtrace);
        out.push('\n');
    }
    out.push('\n');
    out
}

/// Adds `text` to the end of the log at `path` (made, with its folder, when missing). A log grown
/// past `MAX_BYTES` first loses its oldest entries.
pub fn append(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() as usize + text.len() > MAX_BYTES) {
        // Written aside and renamed over, so a reader never finds the log empty or cut
        let old = std::fs::read_to_string(path).unwrap_or_default();
        let aside = path.with_extension(format!("log.{}.tmp", std::process::id()));
        std::fs::write(&aside, newest_half(&old))?;
        std::fs::rename(&aside, path)?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(text.as_bytes())
}

/// Whether a line is an entry's first: the mark, then the time, `UTC, build`
fn is_header(line: &str) -> bool {
    line.starts_with(MARK) && line.contains(" UTC, build ")
}

/// The newer half of a log's text, from the first entry that starts in it
fn newest_half(text: &str) -> &str {
    let mut from = text.len() / 2;
    while !text.is_char_boundary(from) {
        from += 1;
    }
    let mut at = from;
    for line in text[from..].split_inclusive('\n') {
        // Only a whole line counts: the half may begin in the middle of one
        if at > 0 && text.as_bytes()[at - 1] == b'\n' && is_header(line) {
            return &text[at..];
        }
        at += line.len();
    }
    ""
}

/// A panic's message: the text it was given, if it was given text
fn payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic without a message".to_string()
    }
}

/// Puts the hook in place for the whole program: the usual message to stderr, then the entry in
/// the log in the data folder
pub fn install() {
    install_at(path());
}

/// As `install`, with the log at `path` (none: only the usual message)
pub fn install_at(path: Option<PathBuf>) {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        usual(info);
        let Some(path) = path.as_deref() else { return };
        let what = format!("panicked: {}", payload_text(info.payload()));
        let at = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        let thread = std::thread::current();
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let text = entry(&crate::testrun::now_stamp(), build(), std::process::id(), &what, at.as_deref(), Some(thread.name().unwrap_or("unnamed")), &backtrace);
        // Nothing here may panic: stderr may be a closed pipe
        if let Err(e) = append(path, &text) {
            let _ = writeln!(std::io::stderr(), "could not write the crash to {}: {e}", path.display());
        }
    }));
}

/// Notes in the log a failure that ends the game without a panic, and says where it was written
pub fn note(what: &str) {
    let Some(path) = path() else { return };
    let text = entry(&crate::testrun::now_stamp(), build(), std::process::id(), what, None, None, "");
    let said = match append(&path, &text) {
        Ok(()) => format!("noted in {}", path.display()),
        Err(e) => format!("could not write to {}: {e}", path.display()),
    };
    let _ = writeln!(std::io::stderr(), "{said}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_says_when_which_build_what_where_and_how_it_got_there() {
        let e = entry("20261208-042356", "46f1dfd", 42, "panicked: boom", Some("src/a.rs:3:5"), Some("main"), "   0: f\n   1: g\n");
        assert_eq!(e, "##### rr 20261208-042356 UTC, build 46f1dfd, pid 42\npanicked: boom\nat src/a.rs:3:5 (thread main)\nbacktrace:\n   0: f\n   1: g\n\n");
        // A failure with no place and no backtrace is a line under its header
        assert_eq!(entry("s", "b", 1, "could not start", None, None, ""), "##### rr s UTC, build b, pid 1\ncould not start\n\n");
    }

    #[test]
    fn the_log_is_made_with_its_folder_appended_to_and_kept_small() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rogue-reborn").join(FILE);
        append(&path, &entry("1", "b", 1, "first", None, None, "")).unwrap();
        append(&path, &entry("2", "b", 1, "second", None, None, "")).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("##### rr 1 ") && text.contains("first") && text.contains("second"), "{text}");
        // Grown past its size, the oldest entries go and every one left is whole
        let big = "x".repeat(1000);
        for i in 0..400 {
            append(&path, &entry(&i.to_string(), "b", 1, &big, None, None, "")).unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.len() <= MAX_BYTES, "{}", text.len());
        assert!(text.starts_with(MARK) && !text.contains("first") && text.contains("##### rr 399 "));
        // The trim leaves no file aside
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn the_trim_cuts_only_at_an_entrys_first_line() {
        // The mark inside a message, at a line's start but not in a header's shape, is not an entry
        let fake = format!("{MARK}is in the message");
        let text = [entry("1", "b", 1, "first", None, None, ""), entry("2", "b", 1, &format!("{}\n{fake}", "b".repeat(400)), None, None, ""), entry("3", "b", 1, "third", None, None, "")].concat();
        // The half begins in the second entry's long message, before the line with the mark
        assert!((text.find("bbb").unwrap()..text.find("is in the message").unwrap()).contains(&(text.len() / 2)));
        let kept = newest_half(&text);
        assert!(kept.starts_with("##### rr 3 UTC, build b"), "{kept}");
        assert_eq!(newest_half("no entries here at all"), "");
    }

    #[test]
    fn a_panic_is_written_to_the_log_with_its_message_place_build_and_backtrace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        install_at(Some(path.clone()));
        let caught = std::thread::Builder::new().name("crash-test".into()).spawn(|| panic!("the test's own panic {}", 7)).unwrap().join();
        // The usual hook again, for the tests after this one
        let _ = std::panic::take_hook();
        assert!(caught.is_err());
        let text = std::fs::read_to_string(&path).unwrap();
        // Other tests' panics may have been written too while the hook was in place: find ours
        let ours = text.split(MARK).find(|e| e.contains("the test's own panic 7")).unwrap_or_else(|| panic!("{text}"));
        assert!(ours.contains(&format!("build {}", build())), "{ours}");
        assert!(ours.contains("panicked: the test's own panic 7"), "{ours}");
        assert!(ours.contains("src/crashlog.rs:") && ours.contains("(thread crash-test)"), "{ours}");
        assert!(ours.contains("backtrace:"), "{ours}");
    }
}
