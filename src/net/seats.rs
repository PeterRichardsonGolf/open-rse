//! par+: splitscreen
//! The places of a network game that is played by a plan: each player leads one of its teams, and carries what the plan
//! gives that team's leader. The host reads the plan and sends the places with the game's setup, so that every machine
//! deals the same men.

use std::rc::Rc;

use anyhow::Result;

use crate::bytes::{Reader, Writer};
use crate::plan::{Look, Operative, Start};
use crate::sim::Sim;
use crate::sim::dealt::{Load, Seated};
use crate::sim::squad::Squad;

type V3 = [f32; 3];

/// How close two players may start, in map units: 1.5 m
pub const APART: f32 = 150.0;
/// How near one another the men of a team may start: not one in another
const IN_FILE: f32 = 30.0;
/// How far out a player is moved for that, in steps of `APART`, and in how many directions a step looks
const RINGS: usize = 6;
const WAYS: usize = 8;

/// A player's place: the team he leads, who he is with all he carries, where he starts and the way he faces (a view's yaw
/// in degrees)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeatKit {
    pub team: u32,
    pub man: Operative,
    pub at: V3,
    pub yaw: f32,
}

/// The places of players who lead these teams of `start` (each by its place among its teams): each the leader of his team,
/// or the next man where a player before him leads it. Teams that start at one spot are moved apart, to spots that are
/// `clear`: what it says of a spot and one beside it is where a man there stands, if he can.
pub fn seat_kits(start: &Start, teams: &[usize], room_of: impl Fn(V3) -> Option<u32>, clear: impl Fn(V3, V3) -> Option<V3>) -> Vec<SeatKit> {
    places(start, &players_men(teams), teams.len(), room_of, clear)
}

/// Which man of which team each of the players is
fn players_men(teams: &[usize]) -> Vec<(usize, usize)> {
    teams.iter().enumerate().map(|(k, &t)| (t, teams[..k].iter().filter(|&&x| x == t).count())).collect()
}

/// The places of these men, each by his team's place among the teams and his own in it, the first `players` of them the players'
fn places(start: &Start, men: &[(usize, usize)], players: usize, room_of: impl Fn(V3) -> Option<u32>, clear: impl Fn(V3, V3) -> Option<V3>) -> Vec<SeatKit> {
    let mut out: Vec<SeatKit> = Vec::new();
    for (k, &(t, m)) in men.iter().enumerate() {
        let Some(team) = start.teams.get(t) else { continue };
        let (Some(man), Some(&spot)) = (team.members.get(m), team.spots(&room_of).get(m)) else { continue };
        // The AI's men stand as close to their own team as its file has them, but never one in another
        let free = |p: V3| out.iter().all(|o| apart(o.at, p) >= if k >= players && o.team == team.number { IN_FILE } else { APART });
        let own = if k < players { Some(spot) } else { clear(spot, spot) };
        let at = if let Some(p) = own.filter(|&p| free(p)) { p } else { around(spot).find_map(|p| clear(spot, p).filter(|&p| free(p))).unwrap_or(spot) };
        out.push(SeatKit { team: team.number, man: man.clone(), at, yaw: team.yaw });
    }
    out
}

/// Who comes along besides the players
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backup {
    #[default]
    None,
    /// One man behind each player
    Partner,
    /// Every man of the plan, the teams no player leads too
    Full,
}

impl Backup {
    pub fn from_word(word: &str) -> Option<Backup> {
        match word {
            "none" => Some(Backup::None),
            "partner" => Some(Backup::Partner),
            "full" => Some(Backup::Full),
            _ => None,
        }
    }

    /// The word `from_word` reads
    pub fn word(self) -> &'static str {
        match self {
            Backup::None => "none",
            Backup::Partner => "partner",
            Backup::Full => "full",
        }
    }

    /// What the launcher calls it
    pub fn name(self) -> &'static str {
        match self {
            Backup::None => "None",
            Backup::Partner => "Partner",
            Backup::Full => "Fill out",
        }
    }

    /// The next one as the choice goes round, fewer men each time
    pub fn next(self) -> Backup {
        match self {
            Backup::Full => Backup::Partner,
            Backup::Partner => Backup::None,
            Backup::None => Backup::Full,
        }
    }
}

/// How many men come of each team, the players among them: `sizes` the teams' men, `teams` the ones the players lead
///
/// Never more than a game has places for: the largest teams leave their last men at home.
pub fn men_coming(sizes: &[usize], teams: &[usize], backup: Backup) -> Vec<usize> {
    let led = |t: usize| teams.iter().filter(|&&x| x == t).count();
    let mut coming: Vec<usize> = sizes.iter().enumerate().map(|(t, &size)| match backup {
        Backup::None => led(t),
        Backup::Partner => (2 * led(t)).min(size),
        Backup::Full => size,
    }).collect();
    while coming.iter().sum::<usize>() > crate::sim::MOST_MEN {
        // Of teams as large, the last
        let Some(t) = (0..coming.len()).filter(|&t| coming[t] > led(t)).max_by_key(|&t| coming[t]) else { break };
        coming[t] -= 1;
    }
    coming
}

/// The places of a game whose players have men of the AI with them: the players' as `seat_kits` has them, then the men's (`men_coming`)
pub fn seat_men(start: &Start, teams: &[usize], backup: Backup, room_of: impl Fn(V3) -> Option<u32>, clear: impl Fn(V3, V3) -> Option<V3>) -> Vec<SeatKit> {
    let sizes: Vec<usize> = start.teams.iter().map(|t| t.members.len()).collect();
    let coming = men_coming(&sizes, teams, backup);
    let led = |t: usize| teams.iter().filter(|&&x| x == t).count();
    let mut men = players_men(teams);
    // Behind the players in their order for a partner, else team by team
    let mut teams_in_order: Vec<usize> = (0..coming.len()).collect();
    if backup == Backup::Partner {
        teams_in_order.sort_by_key(|&t| teams.iter().position(|&x| x == t).unwrap_or(usize::MAX));
    }
    for t in teams_in_order {
        men.extend((led(t)..coming[t]).map(|m| (t, m)));
    }
    places(start, &men, teams.len(), room_of, clear)
}

/// Puts the men of the seats past the first `players` into the game, team by team, for the AI to play with the plan's
/// `orders`. Whose player leads a team is said once the players are there (`Squad::lead`).
pub fn raise(sim: &mut Sim, nav: Option<crate::net::tactics::Navigation>, seats: &[SeatKit], players: usize, orders: &[(u32, Vec<crate::plan::Step>)]) -> Squad {
    let mut squad = Squad::for_players(nav);
    // par+: rainbow_ai. The Elite teams wait for a player before they fire
    squad.hold_for_players();
    let mut numbers: Vec<u32> = Vec::new();
    for s in seats {
        if !numbers.contains(&s.team) {
            numbers.push(s.team);
        }
    }
    for slot in players..seats.len() {
        sim.seat_player(slot);
    }
    for (slot, s) in seats.iter().enumerate() {
        squad.name(slot, &s.man.name);
        if slot >= players {
            sim.names.push((sim.occupant(slot), s.man.name.clone()));
        }
    }
    for number in numbers {
        let mut team = squad.sibling();
        for slot in (players..seats.len()).filter(|&k| seats[k].team == number) {
            team.take_in(sim, slot);
        }
        team.set_plan(number, orders.iter().find(|o| o.0 == number).map_or(&[], |o| &o.1), false);
        squad.add_team(team);
    }
    // Who each one is: his voice, and the skills the AI plays him by
    let actors: Vec<(usize, crate::actor::Actor)> = sim.seats.iter().enumerate().filter_map(|(slot, s)| Some((slot, s.actor.clone()?))).collect();
    for (slot, actor) in actors {
        squad.set_actor(slot, &actor, "");
        squad.set_stats(slot, crate::sim::brain::skill::Stats::of(&actor));
    }
    (sim.coop, sim.men_go_on) = (true, true);
    squad
}

pub fn apart(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// The floor at `p`, if a man may stand there as well as at `at`: about as high, with room for him and no wall between
pub fn stands_beside(world: &crate::collision::CollisionWorld, at: V3, p: V3) -> Option<V3> {
    let step = world.params().step_up;
    let floor = world.ground_at(p[0], p[2], at[1] + step).filter(|f| (f - at[1]).abs() <= step)?;
    let there = crate::collision::Player::new([p[0], floor, p[2]]);
    if !world.room_to_stand(&there) || world.wall_clearance(&there) < world.params().radius {
        return None;
    }
    // Between the two, over what is stepped on to
    let over = |q: V3| [q[0], q[1] + 2.0 * step, q[2]];
    let (a, b) = (over(at), over(there.pos));
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let far = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1.0);
    world.level_raycast(a, d.map(|x| x / far), far).is_none().then_some(there.pos)
}

/// The spots round `at`, nearest first
pub fn around(at: V3) -> impl Iterator<Item = V3> {
    (1..=RINGS).flat_map(move |ring| (0..WAYS).map(move |way| {
        let (sin, cos) = (way as f32 / WAYS as f32 * std::f32::consts::TAU).sin_cos();
        let far = ring as f32 * (APART + 1.0);
        [at[0] + cos * far, at[1], at[2] + sin * far]
    }))
}

/// Gives a game its places: whoever takes one is dealt what it holds
pub fn seat(sim: &mut Sim, seats: &[SeatKit]) {
    sim.seats = seats.iter().map(|s| {
        let file = crate::util::find_named(std::path::Path::new("data/actor"), &s.man.look.actor);
        Rc::new(Seated { at: s.at, yaw: s.yaw, team: s.team, load: Load::read(&s.man.kit, &s.man.rounds, &s.man.gear), actor: file.and_then(|f| crate::actor::read(&f).ok()) })
    }).collect();
    for slot in 0..sim.players.len() {
        if sim.players[slot].active {
            sim.deal_seat(slot);
        }
    }
}

/// Dresses the man of each place in his plan's uniform with his own face, and loads what draws him and what he carries
pub fn dress(sim: &mut Sim, seats: &[SeatKit], assets: Option<&mut dyn crate::deal::Loads>) {
    let mut faces = Vec::new();
    if let Some(chars) = sim.characters.as_mut() {
        for (slot, s) in seats.iter().enumerate() {
            if let Some(actor) = chars.dress_player(slot, &s.man.look) {
                faces.push((slot, actor));
            }
        }
    }
    if let Some(a) = assets {
        for s in &sim.seats {
            a.load_carried(&s.load.guns);
            a.load_gear(&s.load.grenades);
        }
        a.dressed(&sim.characters, &faces);
    }
}

fn write_list(w: &mut Writer, list: &[(String, u32)]) {
    w.u8(list.len() as u8);
    for (file, n) in list {
        w.string(file);
        w.varint(*n);
    }
}

fn read_list(r: &mut Reader) -> Result<Vec<(String, u32)>> {
    (0..r.u8()?).map(|_| Ok((r.string()?, r.varint()?))).collect()
}

fn write_words(w: &mut Writer, words: &[String]) {
    w.u8(words.len() as u8);
    words.iter().for_each(|s| w.string(s));
}

fn read_words(r: &mut Reader) -> Result<Vec<String>> {
    (0..r.u8()?).map(|_| r.string()).collect()
}

pub fn write_seats(w: &mut Writer, seats: &[SeatKit]) {
    w.u8(seats.len() as u8);
    for s in seats {
        w.u32(s.team);
        w.v3(s.at);
        w.f32(s.yaw);
        let m = &s.man;
        for word in [&m.name, &m.look.actor, &m.look.uniform, &m.look.kit] {
            w.string(word);
        }
        write_words(w, &m.look.models);
        write_list(w, &m.kit);
        write_words(w, &m.rounds);
        write_list(w, &m.gear);
        w.bool(m.avatar);
    }
}

pub fn read_seats(r: &mut Reader) -> Result<Vec<SeatKit>> {
    let n = r.u8()? as usize;
    anyhow::ensure!(n <= crate::sim::MOST_MEN, "{n} places in one game");
    (0..n).map(|_| {
        let (team, at, yaw) = (r.u32()?, r.v3()?, r.f32()?);
        anyhow::ensure!(at.iter().all(|x| x.is_finite()) && yaw.is_finite(), "a place at {at:?} facing {yaw}");
        let (name, actor, uniform, kit_name) = (r.string()?, r.string()?, r.string()?, r.string()?);
        let look = Look { actor, uniform, kit: kit_name, models: read_words(r)? };
        // Each is looked for by its name in its own folder of the game's files
        let files = [&look.actor, &look.uniform].into_iter().chain(&look.models);
        let (kit, rounds, gear) = (read_list(r)?, read_words(r)?, read_list(r)?);
        for file in files.chain(kit.iter().chain(&gear).map(|(f, _)| f)) {
            anyhow::ensure!(!file.contains(['/', '\\', ':']) && !file.contains(".."), "a place with a file called {file}");
        }
        Ok(SeatKit { team, at, yaw, man: Operative { name, look, kit, rounds, gear, avatar: r.bool()? } })
    }).collect()
}

/// A man of a plan with these guns, three magazines to spare for each, and this gear
#[cfg(test)]
pub fn test_man(name: &str, guns: &[&str], gear: &[(&str, u32)]) -> Operative {
    Operative {
        name: name.to_string(),
        look: Look { actor: format!("{name}.act"), uniform: "team_hrt".into(), models: vec!["grey_M_a".into()], kit: "TEST".into() },
        kit: guns.iter().map(|g| (g.to_string(), 3)).collect(),
        rounds: guns.iter().map(|_| String::new()).collect(),
        gear: gear.iter().map(|(f, n)| (f.to_string(), *n)).collect(),
        avatar: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::TeamPlan;

    fn plan(at: [V3; 3]) -> Start {
        let team = |k: usize, names: [&str; 2]| TeamPlan { number: k as u32 + 1, at: at[k], yaw: 90.0 * k as f32, members: names.iter().map(|n| test_man(n, &["pw_mp5.wpn"], &[])).collect(), ..TeamPlan::default() };
        Start { teams: vec![team(0, ["Ann", "Bob"]), team(1, ["Cid", "Dot"]), team(2, ["Eve", "Fay"])], ..Start::default() }
    }

    const SPREAD: [V3; 3] = [[0.0; 3], [1000.0, 0.0, 0.0], [0.0, 0.0, 1000.0]];

    #[test]
    fn each_place_gets_the_leader_of_its_team() {
        let start = plan(SPREAD);
        let seats = seat_kits(&start, &[2, 0], |_| None, |_, p| Some(p));
        assert_eq!(seats.iter().map(|s| (s.team, s.man.name.as_str(), s.yaw)).collect::<Vec<_>>(), [(3, "Eve", 180.0), (1, "Ann", 0.0)]);
        assert_eq!(seats[0].man, start.teams[2].members[0], "with his kit");
        assert_eq!(seats[1].at, start.teams[0].spots(|_| None)[0], "where the team's leader starts");
    }

    #[test]
    fn two_players_of_one_team_are_two_of_its_men() {
        let seats = seat_kits(&plan(SPREAD), &[1, 1], |_| None, |_, p| Some(p));
        assert_eq!(seats.iter().map(|s| s.man.name.as_str()).collect::<Vec<_>>(), ["Cid", "Dot"]);
    }

    #[test]
    fn players_who_would_stand_closer_than_1_5_m_are_moved_apart() {
        // Only the far side of x = -100 is clear
        let clear = |p: V3| p[0] < -100.0;
        let seats = seat_kits(&plan([[0.0; 3]; 3]), &[0, 1, 2], |_| None, |_, p| clear(p).then_some(p));
        for (k, a) in seats.iter().enumerate() {
            for b in &seats[..k] {
                assert!(apart(a.at, b.at) >= 150.0, "{:?} and {:?}", a.at, b.at);
            }
        }
        assert!(seats[1..].iter().all(|s| clear(s.at)));
    }

    fn men(start: &Start, teams: &[usize], backup: Backup) -> Vec<(u32, String)> {
        seat_men(start, teams, backup, |_| None, |_, p| Some(p)).into_iter().map(|s| (s.team, s.man.name)).collect()
    }

    fn named(all: &[(u32, &str)]) -> Vec<(u32, String)> {
        all.iter().map(|(t, n)| (*t, n.to_string())).collect()
    }

    /// Teams of these sizes, whose men are called by team and place: 1a, 1b, 2a
    fn teams_of(sizes: &[usize]) -> Start {
        let teams = sizes.iter().enumerate().map(|(k, &n)| TeamPlan {
            number: k as u32 + 1,
            at: [1000.0 * k as f32, 0.0, 0.0],
            members: (0..n).map(|m| test_man(&format!("{}{}", k + 1, (b'a' + m as u8) as char), &["pw_mp5.wpn"], &[])).collect(),
            ..TeamPlan::default()
        }).collect();
        Start { teams, ..Start::default() }
    }

    #[test]
    fn with_no_backup_only_the_players_come() {
        assert_eq!(men(&teams_of(&[4, 4]), &[1, 0], Backup::None), named(&[(2, "2a"), (1, "1a")]));
    }

    #[test]
    fn a_partner_is_the_next_man_of_each_players_team() {
        assert_eq!(men(&teams_of(&[4, 4, 4]), &[2, 0], Backup::Partner), named(&[(3, "3a"), (1, "1a"), (3, "3b"), (1, "1b")]));
        assert_eq!(men(&teams_of(&[1, 2]), &[0, 1], Backup::Partner), named(&[(1, "1a"), (2, "2a"), (2, "2b")]), "a man alone has none");
    }

    #[test]
    fn full_backup_brings_every_man_and_the_teams_nobody_leads() {
        let start = teams_of(&[2, 3, 1]);
        assert_eq!(men(&start, &[1], Backup::Full), named(&[(2, "2a"), (1, "1a"), (1, "1b"), (2, "2b"), (2, "2c"), (3, "3a")]));
        // Each where the plan puts him
        let seats = seat_men(&start, &[1], Backup::Full, |_| None, |_, p| Some(p));
        assert_eq!(seats[4].at, start.teams[1].spots(|_| None)[2]);
    }

    #[test]
    fn the_men_start_where_a_man_can_stand_and_not_in_each_other() {
        // All of a team at one point, of which only the far side of x = -40 has room
        let mut start = teams_of(&[4]);
        (start.teams[0].file, start.teams[0].at) = (vec![0, 1, 2, 3], [0.0; 3]);
        let room = |p: V3| p[0] < -40.0;
        // (each man's own room but the start's: the file's table has no place for them)
        let seats = seat_men(&start, &[0], Backup::Full, |p| Some((p != [0.0; 3]) as u32), |_, p| room(p).then_some([p[0], 7.0, p[2]]));
        assert_eq!(seats.len(), 4);
        for (k, a) in seats.iter().enumerate().skip(1) {
            assert!(room(a.at) && a.at[1] == 7.0, "man {k} stands on the floor: {:?}", a.at);
            assert!(seats[..k].iter().all(|b| apart(a.at, b.at) >= 30.0), "man {k} has his own spot: {:?}", a.at);
        }
    }

    #[test]
    fn past_the_games_places_the_largest_teams_leave_their_last_men_at_home() {
        let count = |sizes: &[usize], teams: &[usize]| {
            let all = men(&teams_of(sizes), teams, Backup::Full);
            (1..=sizes.len() as u32).map(|t| all.iter().filter(|m| m.0 == t).count()).collect::<Vec<_>>()
        };
        assert_eq!(count(&[6, 6, 6, 6], &[0, 1, 2, 3]), [6, 6, 6, 6], "four full teams all come");
        assert_eq!(count(&[12, 10, 4, 2], &[3, 0]), [9, 9, 4, 2]);
        // The first men of a team stay
        let all = men(&teams_of(&[8, 8, 8, 8]), &[0], Backup::Full);
        assert!(["1a", "1b", "1c", "1f", "4f"].iter().all(|n| all.iter().any(|m| m.1 == *n)));
        assert_eq!(all.len(), crate::sim::MOST_MEN);
    }

    #[test]
    fn a_kit_reads_back_from_the_wire() {
        let mut seats = seat_kits(&plan(SPREAD), &[0, 1, 2], |_| None, |_, p| Some(p));
        seats[1].man = test_man("Gil", &["pw_m4.wpn", "sw_45.wpn"], &[("ex_flash.eq", 3), ("ex_hbsensor.eq", 1)]);
        let mut w = Writer::new();
        write_seats(&mut w, &seats);
        let mut r = Reader::new(&w.0);
        assert_eq!(read_seats(&mut r).unwrap(), seats);
        assert_eq!(r.left(), 0);
        for bad in ["../pw_m4.wpn", "/etc/passwd", "a\\b.wpn", "c:x.wpn"] {
            let mut w = Writer::new();
            seats[1].man.kit[0].0 = bad.to_string();
            write_seats(&mut w, &seats);
            assert!(read_seats(&mut Reader::new(&w.0)).is_err(), "{bad}");
        }
    }
}
