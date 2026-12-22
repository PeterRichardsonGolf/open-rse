//! Starting rr again: a restart (a test run's next scene, the console's `restart`) and a return to
//! the shell after a game.
//!
//! The program started is the file at the path the running one was started from. Installing a
//! new build puts a new file in its place, and Linux then names the running one's file
//! "<path> (deleted)": the new file at the path is started, so the game goes on in the build just
//! installed. On Linux the running program's own image is the last resort.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};

/// What is started when no file is left where the running program was started from: the running
/// program's own image, which stays readable while it runs
#[cfg(target_os = "linux")]
pub const RUNNING_IMAGE: Option<&str> = Some("/proc/self/exe");
#[cfg(not(target_os = "linux"))]
pub const RUNNING_IMAGE: Option<&str> = None;

/// The programs to try, in order. `current` is where the running program says it was started from.
pub fn programs(current: Option<PathBuf>, is_file: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(current) = current {
        let replaced = current.to_str().and_then(|s| s.strip_suffix(" (deleted)")).map(PathBuf::from);
        out.extend([Some(current), replaced].into_iter().flatten().filter(|p| is_file(p)).take(1));
    }
    out.extend(RUNNING_IMAGE.map(PathBuf::from));
    out
}

/// Starts the first of `programs` that `spawn` can start with `words`: the one started, or what
/// each one tried said
pub fn start(programs: &[PathBuf], words: &[OsString], spawn: &mut dyn FnMut(&Path, &[OsString]) -> std::io::Result<()>) -> Result<PathBuf, String> {
    let mut tried = Vec::new();
    for exe in programs {
        match spawn(exe, words) {
            Ok(()) => return Ok(exe.clone()),
            Err(e) => tried.push(format!("{}: {e}", exe.display())),
        }
    }
    Err(if tried.is_empty() { "no program to start".to_string() } else { tried.join("; ") })
}

/// rr again with `words`. `what` names what was being started, for the message a failure gives
/// on stderr and in the crash log. Whether it started.
pub fn again(words: &[OsString], what: &str) -> bool {
    again_with(words, what, &[]).is_some()
}

/// rr again with `words` in this process's place: what waits on this process waits on the new game
/// (see `replace_with`). Never returns
pub fn replace(words: &[OsString], what: &str) -> ! {
    replace_with(words, what, &[])
}

/// rr again with `words` and these environment variables added, in this process's place. Whatever
/// waits on this process (the launcher, which deletes its squad's plan file when the wait ends) waits
/// on until the new game ends, and gets the new game's exit code. On Unix the new game runs in this
/// process (exec: the same pid, nothing left behind); elsewhere this process waits for the new one and
/// ends with its code. Call it once everything this process holds has been let go: exec runs no
/// destructors.
pub fn replace_with(words: &[OsString], what: &str, env: &[(&str, OsString)]) -> ! {
    let list = programs(std::env::current_exe().ok(), &|p: &Path| p.is_file());
    let command = |exe: &Path| {
        let mut command = std::process::Command::new(exe);
        command.args(words);
        for (k, v) in env {
            command.env(k, v);
        }
        command
    };
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    #[cfg(unix)]
    let started = {
        use std::os::unix::process::CommandExt;
        // exec returns only when it failed
        start(&list, words, &mut |exe: &Path, _: &[OsString]| Err(command(exe).exec()))
    };
    #[cfg(not(unix))]
    let started = {
        let mut child = None;
        let started = start(&list, words, &mut |exe: &Path, _: &[OsString]| command(exe).spawn().map(|c| child = Some(c)));
        if let Some(mut child) = child {
            let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(1);
            std::process::exit(code);
        }
        started
    };
    let why = format!("could not start {what}: {}", started.err().unwrap_or_default());
    let _ = writeln!(std::io::stderr(), "{why}");
    crate::crashlog::note(&why);
    std::process::exit(1)
}

/// rr again with `words` and these environment variables added, the process started (None when
/// none could be): a caller that stays up until the new one has shown its window waits on it
pub fn again_with(words: &[OsString], what: &str, env: &[(&str, OsString)]) -> Option<std::process::Child> {
    let list = programs(std::env::current_exe().ok(), &|p: &Path| p.is_file());
    let mut child = None;
    let spawn = &mut |exe: &Path, words: &[OsString]| {
        let mut command = std::process::Command::new(exe);
        command.args(words);
        for (k, v) in env {
            command.env(k, v);
        }
        command.spawn().map(|c| child = Some(c))
    };
    match start(&list, words, spawn) {
        Ok(_) => child,
        Err(tried) => {
            let why = format!("could not start {what}: {tried}");
            let _ = writeln!(std::io::stderr(), "{why}");
            crate::crashlog::note(&why);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stage `restart_child` plays, and the folder it marks
    const STAGE: &str = "RR_TEST_RESTART_STAGE";
    const FOLDER: &str = "RR_TEST_RESTART_FOLDER";

    // The launcher starts a game with a plan file of its own and waits on that process; when the
    // wait ends it deletes the plan. A restart in the game must not end that wait: the restarted
    // game still reads the plan, and the wait ends only with the last game
    #[test]
    fn a_restart_ends_the_wait_on_the_game_only_when_the_restarted_game_ends() {
        let dir = tempfile::tempdir().unwrap();
        let plan = dir.path().join("squad.pln");
        std::fs::write(&plan, "the squad").unwrap();
        let exe = std::env::current_exe().unwrap();
        let mut game = std::process::Command::new(exe)
            .args(["--exact", "relaunch::tests::restart_child", "--test-threads=1", "--nocapture"])
            .env(STAGE, "first")
            .env(FOLDER, dir.path())
            .spawn()
            .unwrap();
        let pid = game.id();
        let status = game.wait().unwrap();
        // The wait ended with the restarted game's own end, after it had read the plan
        assert_eq!(status.code(), Some(7), "the restarted game's exit is the one waited on");
        let said = std::fs::read_to_string(dir.path().join("restarted")).expect("the restarted game ran before the wait ended");
        let (its_pid, read) = said.split_once(' ').unwrap();
        assert_eq!(read, "true", "the restarted game found the plan");
        // On Linux the restarted game is the same process, so nothing waits on a chain of them
        if cfg!(unix) {
            assert_eq!(its_pid, pid.to_string());
        }
    }

    // The game the test above starts: the first stage restarts with the same words, the second
    // says what it found and ends. Run alone (no stage), it does nothing
    #[test]
    fn restart_child() {
        let Some(stage) = std::env::var_os(STAGE) else { return };
        let folder = PathBuf::from(std::env::var_os(FOLDER).unwrap());
        if stage == "first" {
            let words: Vec<OsString> = std::env::args_os().skip(1).collect();
            replace_with(&words, "the test game again", &[(STAGE, OsString::from("again"))]);
        }
        let found = folder.join("squad.pln").exists();
        std::fs::write(folder.join("restarted"), format!("{} {found}", std::process::id())).unwrap();
        std::process::exit(7);
    }

    fn image() -> Vec<PathBuf> {
        RUNNING_IMAGE.map(PathBuf::from).into_iter().collect()
    }

    #[test]
    fn the_new_file_is_started_when_an_install_replaced_the_running_one() {
        let dir = tempfile::tempdir().unwrap();
        let rr = dir.path().join("rr");
        std::fs::write(&rr, b"new build").unwrap();
        // Linux names the running program's file "<path> (deleted)" once a new file took its place
        let gone = PathBuf::from(format!("{} (deleted)", rr.display()));
        let is_file = |p: &Path| p.is_file();
        assert_eq!(programs(Some(gone.clone()), &is_file), [vec![rr.clone()], image()].concat());
        // Nothing at the path any more: only the running image is left to start
        std::fs::remove_file(&rr).unwrap();
        assert_eq!(programs(Some(gone), &is_file), image());
        // The file as it was started is started again, first
        std::fs::write(&rr, b"same build").unwrap();
        assert_eq!(programs(Some(rr.clone()), &is_file), [vec![rr], image()].concat());
        assert_eq!(programs(None, &|_: &Path| true), image());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn on_linux_the_running_image_is_the_last_resort() {
        assert_eq!(programs(None, &|_: &Path| false), [PathBuf::from("/proc/self/exe")]);
    }

    #[test]
    fn the_first_program_that_starts_is_the_one_and_failures_are_said() {
        let list = [PathBuf::from("/gone/rr"), PathBuf::from("/here/rr"), PathBuf::from("/never")];
        let words: Vec<OsString> = ["--shell", "--shell-return", "main_menu"].map(OsString::from).to_vec();
        let mut seen = Vec::new();
        let started = start(&list, &words, &mut |exe, w| {
            seen.push((exe.to_path_buf(), w.to_vec()));
            if exe.starts_with("/gone") { Err(std::io::Error::from(std::io::ErrorKind::NotFound)) } else { Ok(()) }
        });
        assert_eq!(started, Ok(PathBuf::from("/here/rr")));
        // The words go as given, and nothing after the one that started is tried
        assert_eq!(seen.iter().map(|(e, _)| e.clone()).collect::<Vec<_>>(), [PathBuf::from("/gone/rr"), PathBuf::from("/here/rr")]);
        assert!(seen.iter().all(|(_, w)| *w == words));
        let failed = start(&list[..1], &words, &mut |_, _| Err(std::io::Error::from(std::io::ErrorKind::NotFound)));
        assert!(failed.as_ref().is_err_and(|e| e.starts_with("/gone/rr: ")), "{failed:?}");
        assert_eq!(start(&[], &words, &mut |_, _| Ok(())), Err("no program to start".to_string()));
    }
}
