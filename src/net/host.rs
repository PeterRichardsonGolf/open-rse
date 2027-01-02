//! A server started for its host: `rr --host` runs rrsrv as a child, with a key that makes the
//! player who joins with it the host (`RR_HOST_KEY`), and ends it on quitting. rrsrv ends the
//! game by itself if the host leaves, goes quiet or never comes (`--hosted`), so a host whose
//! game crashes leaves nothing running for long.

use std::collections::VecDeque;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

/// How long the server has to load its level and listen
pub const STARTUP: Duration = Duration::from_secs(30);

/// How many of the server's last lines are kept, to show if it fails
const LAST_LINES: usize = 12;

/// A secret for the host: `std`'s hasher keys come from the OS's random source. Never 0, which
/// is no key.
pub fn new_key() -> u64 {
    loop {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
        h.write_u32(std::process::id());
        let key = h.finish();
        if key != 0 {
            return key;
        }
    }
}

/// End this program when its starter goes: the pipe on stdin then closes. What the starter says over it, line by line
pub fn end_with_parent() -> mpsc::Receiver<String> {
    let (said, heard) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let _ = said.send(line);
        }
        std::process::exit(0);
    });
    heard
}

/// What the starter of a split screen says of a window that has ended (`Server::gone`), and the place read back
pub fn gone_words(place: usize) -> String {
    format!("gone {place}")
}

pub fn gone_of(line: &str) -> Option<u8> {
    line.strip_prefix("gone ")?.parse().ok()
}

/// What a split screen's server ends with when its players asked for another hunt like the last (par+: splitscreen)
pub const AGAIN: i32 = 3;

/// rrsrv, running for this player
pub struct HostedServer {
    child: Child,
    /// The server's last lines, in case it fails
    last: Arc<Mutex<VecDeque<String>>>,
}

impl HostedServer {
    /// Start `exe` with `args` and the host `key`, and wait up to `wait` for it to listen. Its
    /// output goes on to ours, each line marked as the server's.
    pub fn start(exe: &Path, args: &[String], key: u64, wait: Duration) -> Result<HostedServer> {
        let mut command = Command::new(exe);
        command.args(args).arg("--hosted").env("RR_HOST_KEY", key.to_string());
        Self::run(command, wait)
    }

    /// The same for a server whose words are all in `command`. It holds a pipe from this program, by which it can tell that
    /// this program is gone (`end_with_parent`)
    pub fn run(command: Command, wait: Duration) -> Result<HostedServer> {
        Self::run_logged(command, wait, None)
    }

    /// `run`, with all the server says kept in the file `log` too
    pub fn run_logged(command: Command, wait: Duration, log: Option<&Path>) -> Result<HostedServer> {
        Ok(Self::run_watched(command, wait, log, &mut || true)?.expect("never left"))
    }

    /// `run_logged`, asking `go_on` while it waits: once that is false the server is ended, and there is none
    pub fn run_watched(mut command: Command, wait: Duration, log: Option<&Path>, go_on: &mut dyn FnMut() -> bool) -> Result<Option<HostedServer>> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW: no console of its own
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().with_context(|| format!("could not start {}", command.get_program().to_string_lossy()))?;
        let last = Arc::new(Mutex::new(VecDeque::new()));
        let (listening, heard) = mpsc::channel();
        let out: Box<dyn Read + Send> = Box::new(child.stdout.take().expect("piped"));
        let err: Box<dyn Read + Send> = Box::new(child.stderr.take().expect("piped"));
        // One that cannot be written is no reason not to play
        let log = log.and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()).map(|f| Arc::new(Mutex::new(f)));
        // Both are read to the end, so that neither pipe fills and stops the server
        for pipe in [out, err] {
            let (last, listening, log) = (last.clone(), listening.clone(), log.clone());
            std::thread::spawn(move || {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    println!("server: {line}");
                    if let Some(log) = &log {
                        let _ = writeln!(log.lock().unwrap(), "{line}");
                    }
                    if line.contains("listening on port") {
                        let _ = listening.send(());
                    }
                    let mut last = last.lock().unwrap();
                    last.push_back(line);
                    if last.len() > LAST_LINES {
                        last.pop_front();
                    }
                }
            });
        }
        let mut server = HostedServer { child, last };
        let start = Instant::now();
        loop {
            if heard.recv_timeout(Duration::from_millis(50)).is_ok() {
                return Ok(Some(server));
            }
            if !go_on() {
                return Ok(None);
            }
            if let Some(status) = server.child.try_wait()? {
                // What it said before it stopped
                std::thread::sleep(Duration::from_millis(100));
                bail!("the server stopped ({status}): {}", server.last_lines());
            }
            if start.elapsed() > wait {
                bail!("the server did not start within {} seconds: {}", wait.as_secs(), server.last_lines());
            }
        }
    }

    /// Say a line to it (`end_with_parent`). One that has ended hears nothing
    pub fn tell(&mut self, line: &str) {
        if let Some(pipe) = self.child.stdin.as_mut() {
            let _ = writeln!(pipe, "{line}").and_then(|()| pipe.flush());
        }
    }

    pub fn last_lines(&self) -> String {
        self.last.lock().unwrap().iter().cloned().collect::<Vec<_>>().join(" / ")
    }

    /// Whether it is still running
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// What it ended with, once it has ended
    pub fn code(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().and_then(|s| s.code())
    }

    /// End it, and wait for it to be gone, as dropping it does
    pub fn stop(self) {}
}

impl Drop for HostedServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How long the server's updates take, told once a minute: a game whose updates take longer than its ticks falls behind
#[derive(Default)]
pub struct Load {
    since: f64,
    took: Vec<f32>,
}

/// How often the load is told, in seconds
const LOAD_EVERY: f64 = 60.0;

impl Load {
    /// One update that went on in the game took this many milliseconds
    pub fn took(&mut self, ms: f32) {
        self.took.push(ms);
    }

    /// The last minute in words, once it is over
    pub fn minute(&mut self, now: f64) -> Option<String> {
        if now - self.since < LOAD_EVERY || self.took.is_empty() {
            return None;
        }
        self.since = now;
        let mut took = std::mem::take(&mut self.took);
        took.sort_by(f32::total_cmp);
        let at = |part: usize| took[(took.len() * part / 100).min(took.len() - 1)];
        Some(format!("server load: {} updates, half under {:.1} ms, 99 of 100 under {:.1} ms, the longest {:.1} ms", took.len(), at(50), at(99), at(100)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_is_told_once_a_minute_and_begins_anew() {
        let mut load = Load::default();
        (1..=200).for_each(|n| load.took(n as f32 / 10.0));
        assert_eq!(load.minute(59.0), None);
        assert_eq!(load.minute(60.0).unwrap(), "server load: 200 updates, half under 10.1 ms, 99 of 100 under 19.9 ms, the longest 20.0 ms");
        assert_eq!(load.minute(121.0), None, "nothing went on since");
        load.took(3.0);
        assert!(load.minute(122.0).unwrap().contains("1 updates"));
    }

    #[test]
    fn a_key_is_never_zero_and_never_the_same() {
        let keys: Vec<u64> = (0..100).map(|_| new_key()).collect();
        assert!(keys.iter().all(|&k| k != 0));
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len());
    }

    #[test]
    fn a_server_that_is_not_there_is_reported() {
        let Err(e) = HostedServer::start(Path::new("no/such/rrsrv"), &[], 1, Duration::from_secs(1)) else { panic!("it started") };
        assert!(format!("{e:#}").contains("could not start"), "{e:#}");
    }
}
