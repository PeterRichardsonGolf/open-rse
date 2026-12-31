//! Finding games on the local network. A hosting server answers a short question a player's launcher sends by
//! broadcast: the level, the kind of game, the players and places, the host's player name, the build and the active
//! mods. The answer holds no names of machines and no paths, is never longer than the question (so a server cannot be used to flood
//! another), and only goes to addresses of the local network.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

/// The port a hosted game listens on, and the one the question is sent to
pub const PORT: u16 = 27960;
/// The bytes of a question, padded to this; no answer is longer
pub const QUESTION: usize = 1024;
/// Seconds between questions, and how long a game stays listed without an answer
pub const ASK_EVERY: f64 = 1.0;
pub const KEPT_FOR: f64 = 5.0;
/// The exit codes of `rr` when a network game could not start, for the launcher to say why
pub const EXIT_NO_ANSWER: i32 = 4;
pub const EXIT_OTHER_BUILD: i32 = 5;
pub const EXIT_REFUSED: i32 = 6;
pub const EXIT_NO_SERVER: i32 = 7;
pub const EXIT_OTHER_MODS: i32 = 8;

/// The exit code for a server's refusal that says `why`
pub fn refused_exit(why: &str) -> i32 {
    if why.starts_with(OTHER_BUILD) { EXIT_OTHER_BUILD } else { EXIT_REFUSED }
}

/// How the server's refusal of another build starts
pub const OTHER_BUILD: &str = "this server runs build";

const MAGIC: &[u8; 4] = b"RRLN";
const VERSION: u8 = 1;
const ASK: u8 = 1;
const ANSWER: u8 = 2;
/// The longest level name and build name an answer carries, in bytes
const LEVEL_MOST: usize = 96;
const BUILD_MOST: usize = 64;
const NAME_MOST: usize = 64;
/// The most games a search lists
const GAMES_MOST: usize = 32;

/// The kind of game a server hosts
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Hunt,
    Team,
}

/// What a server says of its game
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// A number of the server's own, so one heard twice (by two addresses) is listed once
    pub id: u64,
    pub kind: Kind,
    /// The hunt's mission name, or the team game's level as `rr --level` takes it
    pub level: String,
    pub players: u8,
    pub places: u8,
    pub build: String,
    /// The host's player name
    pub host: String,
    /// The active mods in order, as many as an answer holds, and how many there are
    pub mods: Vec<String>,
    pub mod_count: u8,
}

fn head(kind: u8, nonce: u32) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend([VERSION, kind]);
    out.extend(nonce.to_le_bytes());
    out
}

/// The nonce of a packet of `kind`, and what follows it
fn open(bytes: &[u8], kind: u8) -> Option<(u32, &[u8])> {
    let rest = bytes.strip_prefix(MAGIC)?.strip_prefix(&[VERSION, kind])?;
    let (nonce, rest) = rest.split_first_chunk()?;
    Some((u32::from_le_bytes(*nonce), rest))
}

/// The question a search sends, padded so that no answer is longer
pub fn question(nonce: u32) -> Vec<u8> {
    let mut out = head(ASK, nonce);
    out.resize(QUESTION, 0);
    out
}

/// The nonce of a question; nothing for any other packet, one shorter or longer than a question among them
pub fn asked(bytes: &[u8]) -> Option<u32> {
    (bytes.len() == QUESTION).then(|| open(bytes, ASK)).flatten().map(|(nonce, _)| nonce)
}

/// Writes `text` as its length and bytes, cut to `most` bytes at a letter's end
fn put(out: &mut Vec<u8>, text: &str, most: usize) {
    let mut cut = text.len().min(most);
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    out.push(cut as u8);
    out.extend(&text.as_bytes()[..cut]);
}

/// A text of at most `most` bytes, without the letters that would upset a list, and what follows it
fn take(bytes: &[u8], most: usize) -> Option<(String, &[u8])> {
    let (&n, rest) = bytes.split_first()?;
    let (text, rest) = rest.split_at_checked(n as usize).filter(|_| n as usize <= most)?;
    Some((std::str::from_utf8(text).ok()?.chars().filter(|c| !c.is_control()).collect(), rest))
}

pub fn answer(nonce: u32, l: &Listing) -> Vec<u8> {
    let mut out = head(ANSWER, nonce);
    out.extend(l.id.to_le_bytes());
    out.extend([matches!(l.kind, Kind::Team) as u8, l.players, l.places]);
    put(&mut out, &l.level, LEVEL_MOST);
    put(&mut out, &l.build, BUILD_MOST);
    put(&mut out, &l.host, NAME_MOST);
    let at = out.len();
    out.extend([l.mod_count, 0]);
    for m in &l.mods {
        if out.len() + 1 + m.len().min(NAME_MOST) > QUESTION {
            break;
        }
        put(&mut out, m, NAME_MOST);
        out[at + 1] += 1;
    }
    out
}

/// What an answer to the question with `nonce` says; nothing for any other packet
pub fn heard(bytes: &[u8], nonce: u32) -> Option<Listing> {
    let (their, rest) = (bytes.len() <= QUESTION).then(|| open(bytes, ANSWER)).flatten()?;
    let (id, rest) = rest.split_first_chunk()?;
    let (&[kind, players, places], rest) = rest.split_first_chunk()?;
    let kind = match kind {
        0 => Kind::Hunt,
        1 => Kind::Team,
        _ => return None,
    };
    let (level, rest) = take(rest, LEVEL_MOST)?;
    let (build, rest) = take(rest, BUILD_MOST)?;
    let (host, rest) = take(rest, NAME_MOST)?;
    let (&[mod_count, listed], mut rest) = rest.split_first_chunk()?;
    let mut mods = Vec::new();
    for _ in 0..listed {
        let (m, after) = take(rest, NAME_MOST)?;
        mods.push(m);
        rest = after;
    }
    (their == nonce && rest.is_empty() && listed <= mod_count).then_some(Listing { id: u64::from_le_bytes(*id), kind, level, players, places, build, host, mods, mod_count })
}

/// What differs between the host's mods and `mine`, both in the order searched; None when they are the same
pub fn mods_differ(host: &[String], mine: &[String]) -> Option<String> {
    use crate::gamedata::fold;
    let same = |a: &[String], b: &[String]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| fold(a) == fold(b));
    if same(host, mine) {
        return None;
    }
    let only = |a: &[String], b: &[String]| a.iter().filter(|m| !b.iter().any(|n| fold(n) == fold(m))).cloned().collect::<Vec<_>>().join(", ");
    let (missing, extra) = (only(host, mine), only(mine, host));
    let mut said = Vec::new();
    if !missing.is_empty() {
        said.push(format!("The host has these mods, which are not on here: {missing}."));
    }
    if !extra.is_empty() {
        said.push(format!("These mods are on here but not on the host: {extra}."));
    }
    Some(if said.is_empty() { "The same mods are on in another order.".to_string() } else { said.join(" ") })
}

/// `mods_differ` for a game found, whose answer may not have held every name
pub fn listed_mods_differ(l: &Listing, mine: &[String]) -> Option<String> {
    let held = l.mods.len().min(mine.len());
    if l.mods.len() == l.mod_count as usize {
        mods_differ(&l.mods, mine)
    } else if l.mod_count as usize == mine.len() && mods_differ(&l.mods, &mine[..held]).is_none() {
        None
    } else {
        Some("The host has other mods on.".to_string())
    }
}

/// Where `rr` leaves the reason a game could not be joined, for the launcher to show
pub fn why_file() -> Option<std::path::PathBuf> {
    crate::gamedata::our_sets_root().map(|d| d.join("join-refused.txt"))
}

/// Whether an address is one of the local network's (or this machine)
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

/// A game found
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub at: SocketAddr,
    pub listing: Listing,
}

/// The games heard of lately, in the order first heard
#[derive(Debug, Default)]
pub struct Games {
    list: Vec<(Game, f64)>,
}

impl Games {
    pub fn note(&mut self, at: SocketAddr, listing: Listing, now: f64) {
        let room = self.list.len() < GAMES_MOST;
        match self.list.iter_mut().find(|(g, _)| g.listing.id == listing.id) {
            Some((g, seen)) => (g.listing, *seen) = (listing, now),
            None if room => self.list.push((Game { at, listing }, now)),
            None => {}
        }
    }

    pub fn prune(&mut self, now: f64) {
        self.list.retain(|(_, seen)| now - seen <= KEPT_FOR);
    }

    pub fn list(&self) -> Vec<Game> {
        self.list.iter().map(|(g, _)| g.clone()).collect()
    }
}

/// A search for games: asks every so often and keeps what answers
pub struct Search {
    /// One that leaves by the card the system picks, and one that leaves by the card of `own_address`: a PC with virtual
    /// cards sends a broadcast out by one of those
    sockets: Vec<UdpSocket>,
    nonce: u32,
    to: Vec<SocketAddr>,
    asked: Option<f64>,
    games: Games,
}

impl Search {
    /// A search of the local network and this machine
    pub fn new() -> io::Result<Search> {
        Search::at(vec![SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, PORT)), SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT))])
    }

    /// A search that asks these addresses
    pub fn at(to: Vec<SocketAddr>) -> io::Result<Search> {
        let open = |from: Ipv4Addr| -> io::Result<UdpSocket> {
            let socket = UdpSocket::bind((from, 0))?;
            socket.set_nonblocking(true)?;
            socket.set_broadcast(true)?;
            Ok(socket)
        };
        let mut sockets = vec![open(Ipv4Addr::UNSPECIFIED)?];
        sockets.extend(own_address().and_then(|ip| open(ip).ok()));
        Ok(Search { sockets, nonce: crate::net::host::new_key() as u32, to, asked: None, games: Games::default() })
    }

    /// Asks again when it is time, reads the answers and says which games there are
    pub fn poll(&mut self, now: f64) -> Vec<Game> {
        if self.asked.is_none_or(|t| now - t >= ASK_EVERY) {
            self.asked = Some(now);
            let q = question(self.nonce);
            // A network that cannot be sent to (none, or one address of several) is asked again next time
            for (socket, &to) in self.sockets.iter().flat_map(|s| self.to.iter().map(move |to| (s, to))) {
                let _ = socket.send_to(&q, to);
            }
        }
        // One longer than any answer is read long enough to be seen to be
        let mut buf = [0; QUESTION + 1];
        // Bounded, so that a flood cannot hold the window; an error may be an earlier send's, reported late
        for socket in &self.sockets {
            for _ in 0..GAMES_MOST * 4 {
                match socket.recv_from(&mut buf) {
                    Ok((n, from)) => {
                        if let Some(l) = heard(&buf[..n], self.nonce).filter(|_| is_local(from.ip())) {
                            self.games.note(from, l, now);
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(_) => continue,
                }
            }
        }
        self.games.prune(now);
        self.games.list()
    }
}

/// This machine's address on the local network, to tell another player. None with no network
pub fn own_address() -> Option<Ipv4Addr> {
    // Connecting a datagram socket sends nothing: it only picks the network card a packet would leave by. First the card
    // that leads out of the house (an address kept for examples, which nobody has), as a virtual card leads nowhere; with
    // no way out, the card of a broadcast
    [Ipv4Addr::new(192, 0, 2, 1), Ipv4Addr::BROADCAST].into_iter().find_map(|to| {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.set_broadcast(true).ok()?;
        socket.connect((to, PORT)).ok()?;
        match socket.local_addr().ok()?.ip() {
            IpAddr::V4(ip) if ip.is_private() || ip.is_link_local() => Some(ip),
            _ => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::link::{Addr, Conditions, FakeNet, Link};
    use crate::net::server::Server;

    fn listing() -> Listing {
        Listing { id: 7, kind: Kind::Hunt, level: "rm05_tht".into(), players: 2, places: 8, build: "872df233-dirty.abc123".into(), host: "PLAYER 1".into(), mods: vec!["Black Thorn".into()], mod_count: 1 }
    }

    #[test]
    fn a_refusal_for_another_build_is_told_from_the_others() {
        assert_eq!(refused_exit(&format!("{OTHER_BUILD} a, and you have b")), EXIT_OTHER_BUILD);
        assert_eq!(refused_exit("the game is full"), EXIT_REFUSED);
    }

    #[test]
    fn a_question_and_its_answer_come_through() {
        let q = question(0xfeed);
        assert_eq!(q.len(), QUESTION);
        assert_eq!(asked(&q), Some(0xfeed));
        let a = answer(0xfeed, &listing());
        assert!(a.len() <= q.len(), "{}", a.len());
        assert_eq!(heard(&a, 0xfeed), Some(listing()));
        assert_eq!(heard(&a, 0xbeef), None, "an answer to another question");
        let team = Listing { kind: Kind::Team, level: "Arena/arena".into(), ..listing() };
        assert_eq!(heard(&answer(1, &team), 1), Some(team));
    }

    #[test]
    fn an_answer_is_never_longer_than_the_question() {
        let long = Listing { level: "é".repeat(4000), build: "b".repeat(4000), host: "h".repeat(4000), mods: vec!["m".repeat(200); 40], mod_count: 40, ..listing() };
        let a = answer(1, &long);
        assert!(a.len() <= QUESTION, "{}", a.len());
        let got = heard(&a, 1).expect("cut short, still an answer");
        assert!(got.level.len() <= LEVEL_MOST && got.build.len() <= BUILD_MOST);
        assert!(got.mods.len() < 40 && got.mod_count == 40, "as many names as fit, and how many there are");
    }

    #[test]
    fn malformed_and_oversized_packets_are_dropped() {
        let (q, a) = (question(1), answer(1, &listing()));
        assert_eq!(asked(&[]), None);
        assert_eq!(asked(&q[..QUESTION - 1]), None, "short: an answer to it could be longer than it");
        assert_eq!(asked(&[q.clone(), vec![0]].concat()), None, "oversized");
        assert_eq!(asked(&vec![0; QUESTION]), None, "not one of ours");
        for cut in 0..a.len() {
            assert_eq!(heard(&a[..cut], 1), None, "cut at {cut}");
        }
        assert_eq!(heard(&[a.clone(), vec![0]].concat(), 1), None, "bytes after the end");
        assert_eq!(heard(&[a.clone(), vec![0; 2000]].concat(), 1), None);
        // Every byte of each changed, and noise: nothing panics
        let mut seed = 0x9e37_79b9_u64;
        for packet in [&q, &a] {
            for at in 0..packet.len() {
                for value in [0, 1, 127, 128, 255] {
                    let mut p = packet.clone();
                    p[at] = value;
                    let _ = (asked(&p), heard(&p, 1));
                }
            }
        }
        for _ in 0..5000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let noise: Vec<u8> = (0..seed % 1300).map(|i| (seed >> (i % 57)) as u8).collect();
            let _ = (asked(&noise), heard(&noise, 1));
            let _ = heard(&[&a[..10], &noise].concat(), 1);
        }
    }

    #[test]
    fn words_that_would_upset_a_list_are_taken_out() {
        let odd = Listing { level: "a\nb\u{1b}[2Jc".into(), ..listing() };
        assert_eq!(heard(&answer(1, &odd), 1).unwrap().level, "ab[2Jc");
    }

    #[test]
    fn mods_that_differ_are_named() {
        let m = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(mods_differ(&m(&["A", "B"]), &m(&["a", "b"])), None);
        assert_eq!(mods_differ(&m(&["A", "B"]), &m(&["B", "C"])).unwrap(), "The host has these mods, which are not on here: A. These mods are on here but not on the host: C.");
        assert_eq!(mods_differ(&m(&[]), &m(&["C"])).unwrap(), "These mods are on here but not on the host: C.");
        assert_eq!(mods_differ(&m(&["A", "B"]), &m(&["B", "A"])).unwrap(), "The same mods are on in another order.");
        let cut = Listing { mods: m(&["A"]), mod_count: 3, ..listing() };
        assert_eq!(listed_mods_differ(&cut, &m(&["A", "B", "C"])), None, "the names held agree and the count");
        assert!(listed_mods_differ(&cut, &m(&["A"])).is_some());
    }

    #[test]
    fn only_the_local_network_is_local() {
        for ip in [[127, 0, 0, 1], [10, 1, 2, 3], [172, 16, 0, 9], [192, 168, 1, 20], [169, 254, 3, 4]] {
            assert!(is_local(IpAddr::V4(ip.into())), "{ip:?}");
        }
        for ip in [[8, 8, 8, 8], [172, 32, 0, 1], [100, 1, 1, 1], [0, 0, 0, 0]] {
            assert!(!is_local(IpAddr::V4(ip.into())), "{ip:?}");
        }
    }

    #[test]
    fn a_game_heard_twice_is_listed_once_and_one_gone_quiet_is_dropped() {
        let at = |p| SocketAddr::from((Ipv4Addr::LOCALHOST, p));
        let mut g = Games::default();
        g.note(at(1), listing(), 0.0);
        g.note(at(2), Listing { id: 8, ..listing() }, 0.0);
        g.note(at(3), Listing { players: 3, ..listing() }, 1.0);
        let l = g.list();
        assert_eq!(l.len(), 2);
        // The address first heard is kept, with what was said last
        assert_eq!((l[0].at, l[0].listing.players), (at(1), 3));
        g.prune(KEPT_FOR + 0.5);
        assert_eq!(g.list().iter().map(|x| x.listing.id).collect::<Vec<_>>(), [7]);
        g.prune(KEPT_FOR + 1.5);
        assert!(g.list().is_empty());
    }

    #[test]
    fn a_search_finds_a_server_by_asking_and_not_by_its_address_typed() {
        let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        server.set_nonblocking(true).unwrap();
        let mut search = Search::at(vec![server.local_addr().unwrap()]).unwrap();
        let start = std::time::Instant::now();
        let found = loop {
            let found = search.poll(start.elapsed().as_secs_f64());
            if !found.is_empty() {
                break found;
            }
            let mut buf = [0; 2048];
            if let Ok((n, from)) = server.recv_from(&mut buf) {
                if let Some(nonce) = asked(&buf[..n]) {
                    server.send_to(&answer(nonce, &listing()), from).unwrap();
                }
            }
            assert!(start.elapsed().as_secs() < 5, "nothing found");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(found[0].listing, listing());
        assert_eq!(found[0].at, server.local_addr().unwrap());
    }

    /// A link whose peers are all somewhere else
    struct Far<L>(L);

    impl<L: Link> Link for Far<L> {
        fn send(&mut self, to: Addr, bytes: &[u8]) {
            self.0.send(to, bytes);
        }
        fn recv(&mut self) -> Option<(Addr, Vec<u8>)> {
            self.0.recv()
        }
        fn is_local(&self, _: Addr) -> bool {
            false
        }
    }

    fn demo_server() -> Server {
        let setup = crate::net::lab::demo_setup();
        Server::new(crate::net::setup::build_sim(&setup).unwrap(), setup, "b1", vec![[0.0; 3]])
    }

    fn answers(server: &mut Server, far: bool) -> Vec<Vec<u8>> {
        let net = FakeNet::new(1, Conditions::NONE);
        let (mine, mut theirs) = (net.endpoint(), net.endpoint());
        theirs.send(1, &question(5));
        net.set_time(0.1);
        if far {
            server.update(0.1, &mut Far(mine));
        } else {
            let mut mine = mine;
            server.update(0.1, &mut mine);
        }
        net.set_time(0.2);
        std::iter::from_fn(|| theirs.recv()).map(|(_, b)| b).filter(|b| b.starts_with(MAGIC)).collect()
    }

    #[test]
    fn a_server_answers_only_when_it_has_a_game_to_list_and_only_the_local_network() {
        let mut server = demo_server();
        assert!(answers(&mut server, false).is_empty(), "not a hosted game");
        server.set_listing(Kind::Hunt, "rm05_tht", 8);
        let got = answers(&mut server, false);
        assert_eq!(got.len(), 1);
        let l = heard(&got[0], 5).unwrap();
        assert_eq!((l.kind, l.level.as_str(), l.players, l.places, l.build.as_str()), (Kind::Hunt, "rm05_tht", 0, 8, "b1"));
        assert!(l.id != 0);
        assert!(answers(&mut server, true).is_empty(), "an address of somewhere else");
    }
}

