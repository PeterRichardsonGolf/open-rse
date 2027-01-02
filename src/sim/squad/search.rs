//! A team's search of the map, room by room: the sectors the walk grid's patches make, the memory
//! of which of them have been swept, and the rules that pick the next one (the cheapest walk, or
//! with the ordered search a fixed order, a floor's rooms at a time: see `sweep_order` and
//! `next_stage`) and tell a team that has stopped making headway. Nothing here reads the game:
//! `search_run.rs` turns what it picks into the team's orders.
//!
//! The numbers are ours: the original has no search order.

use std::fmt;

use crate::net::bot::{angle_between, sub, yaw_of};
use crate::net::tactics::Patch;
use crate::plan::{RoeMode, RoeSpeed, Step};
use crate::sim::nav::{Blockers, Flood};
use super::houses::{self, Doorway};
use super::LISTEN_FOR;
use crate::sim::tactical::rooms::DoorEdge;

type V3 = [f32; 3];

/// A sector is walked once an operative stands this near it, level with it (ours)
pub const ARRIVE: f32 = 300.0;
/// Standing this near a point is being on it, whatever hides it from the eye
const ON_IT: f32 = 60.0;
/// Seconds before a point stood at is looked at again
const STOOD_AGAIN: f32 = 0.5;
/// How far the leader must move for it to count as progress (ours)
pub const PROGRESS_STEP: f32 = 120.0;
/// How long without progress, with nothing to wait for, is a stall (ours)
pub const STALL_AFTER: f32 = 8.0;
/// How long a sector a team stalled on is left alone by that team (ours)
pub const COOL_FOR: f32 = 60.0;
/// How long a team that found no way to a sector waits before looking again (ours)
pub const NO_ROUTE_WAIT: f32 = 5.0;
/// How far an operative sees a sector's point, and how far in an open room, and how far to each
/// side of where it looks (degrees) (ours)
pub const SEEN_REACH: f32 = 1500.0;
pub const SEEN_REACH_OPEN: f32 = 2500.0;
pub const SEEN_HALF_CONE: f32 = 100.0;
/// The lines of sight cast in a tick, for all the operatives that look (ours)
pub const RAYS_PER_TICK: u32 = 8;
/// The work a tick spends on the flood that prices every sector (ours)
pub const FLOOD_WORK: usize = 20_000;
/// A sector is level with an operative within this height: a patch's floor band, as the grid cuts them
const BAND: f32 = crate::net::tactics::FLOOR;
/// How far above a sector's floor point it is looked at (ours)
pub const LOOK_UP: f32 = 100.0;
/// A team gives a sector up after it has stalled on it this many times (ours)
pub const GIVE_UP_AFTER: u32 = 2;
/// A team that is kept busy (a member fights, a step runs) this long without a break is no longer
/// counted busy: the stall clock runs again (ours)
pub const BUSY_CAP: f32 = 20.0;
/// What a sector given up is cooled until
pub const GIVEN_UP: f32 = f32::INFINITY;
/// How long a door entry may take in all before it is given up and the door is left (ours; each of
/// its steps has limits of its own, so this only ends one that none of them ends)
pub const ENTRY_CAP: f32 = 90.0;
/// How many entries a door gets that leave it shut before the team stops trying it (ours)
pub const ENTRY_TRIES: u32 = 2;
/// A terrorist seen is a contact behind a door that is this near it, on its far side (ours)
pub const CONTACT_REACH: f32 = 1500.0;
/// ... and only on the doorway's own floor: this far above or below it at most (ours: the sectors' floor band)
pub const CONTACT_BAND: f32 = crate::net::tactics::FLOOR;
/// How long a team holds the sector it picked for itself, other teams keeping off it, before a team
/// that has not got there in that time lets it go as it does one it stalled on; time it is busy
/// (a door entry, a fight) does not count (ours)
pub const CLAIM_FOR: f32 = 90.0;
/// A sector this near (flat, and on its floor band) to one another team is going to is one the two teams would sweep side
/// by side: it costs `SPREAD_COST` more to pick, for each such team (ours)
pub const SPREAD: f32 = 1200.0;
/// What a sector near another team's costs more, in walk cost (ours)
pub const SPREAD_COST: f32 = 1200.0;

/// With the ordered search, a sector whose walk is within this of the nearest's is as near as it,
/// and the plan's order settles which goes: about a room's length (ours)
/// par+: team_search_help
pub const NEAR_TIE: f32 = ROOM_RADIUS;
/// What a hot sector's walk counts for less, so that it pulls a team only where it is near for that
/// team
pub const HOT_NEARER: f32 = 400.0;

/// A room grows from a seed over the points within this flat distance of it with a clear line (ours)
pub const ROOM_RADIUS: f32 = 700.0;
/// A sector of this many points or fewer joins a neighbour across an edge that is not a door (ours)
pub const TINY_ROOM: usize = 2;
/// How near (flat) points of two sectors are to be neighbours (ours)
pub const NEIGHBOUR_REACH: f32 = 1000.0;
/// A point is seen by an operative who walks this near it, level with it (ours)
pub const WALKED_NEAR: f32 = 150.0;
/// A pick prices only this many sectors, the nearest by straight line (ours)
pub const SHORTLIST: usize = 4;
/// A floor between a team and a sector adds this much to its straight line (ours)
pub const FLOOR_PENALTY: f32 = 1500.0;

/// How far a place off the grid (where a shot was heard from) may be from the sector it is put in:
/// a cell's width (ours)
pub const NEAREST_REACH: f32 = 800.0;

/// Which teams an order to search (or to stop) is for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchScope {
    /// The player's own team
    Own,
    /// The team of this number (0 to 3: blue, red, green, gold)
    Team(u32),
    /// Every team the player is not in
    AllAi,
    /// Every team
    All,
}

/// The words the console takes for the teams a search order is for, in the order of `SearchScope::index`
const SCOPE_WORDS: [&str; 6] = ["blue", "red", "green", "gold", "others", "all"];

impl SearchScope {
    /// The scope by its console word: a team's colour, `others` or `all`
    pub fn from_word(word: &str) -> Option<SearchScope> {
        match SCOPE_WORDS.iter().position(|w| w.eq_ignore_ascii_case(word))? {
            4 => Some(SearchScope::AllAi),
            5 => Some(SearchScope::All),
            n => Some(SearchScope::Team(n as u32)),
        }
    }

    /// Where its word stands in `SCOPE_WORDS`; none for the player's own team (which has no word) or
    /// a team number past the four
    pub fn index(self) -> Option<usize> {
        match self {
            SearchScope::Team(n) if n < 4 => Some(n as usize),
            SearchScope::AllAi => Some(4),
            SearchScope::All => Some(5),
            _ => None,
        }
    }

    /// Its console word
    pub fn word(self) -> Option<&'static str> {
        self.index().map(|i| SCOPE_WORDS[i])
    }
}

/// One place the team has to sweep: a patch of the grid
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sector {
    pub at: V3,
    pub room: u32,
    pub node: u32,
    /// Whether the room it is in is open to the sky
    pub open: bool,
}

/// What is known of a sector
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SectorState {
    Unswept,
    /// Walked or seen at this time, by this team
    Swept { at: f32, by: u32 },
    /// A terrorist still up was seen here, last at this time: it is searched first, and only an
    /// operative who walks it with no terrorist in sight there sweeps it (a look from afar does not)
    Hot { since: f32 },
}

/// An operative who fell: where, where he was shot from and by which terrorist when that is known, and when
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fell {
    /// The operative's slot
    pub who: usize,
    pub at: V3,
    pub from: Option<V3>,
    pub shooter: Option<usize>,
    pub t: f32,
}

/// A sector swept: which, how (`walk`: an operative stood near its last points; `look`: one saw
/// them), from where (the feet or the eye) and by which team, for the search's log
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swept {
    pub sector: usize,
    pub how: &'static str,
    pub from: V3,
    pub by: u32,
}

/// A corner given up: of which sector, where, by which team, and why, for the search's log
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GivenUp {
    pub sector: usize,
    pub at: V3,
    pub by: u32,
    pub why: &'static str,
}

/// The corners a search has to look into: the near corners beside each doorway of `edges`, on each
/// side, with the room each is in and the middle of its doorway. A room open to the sky (`open`) has none, and a side whose wall
/// is nearer than a body's `radius` has no place for one: the corner would lie in that wall
pub fn room_corners(edges: &[DoorEdge], radius: f32, open: &[u32]) -> Vec<(V3, u32, V3)> {
    edges.iter().filter(|e| !open.contains(&e.room))
        .flat_map(|e| e.corners.iter().zip([e.traces.minus, e.traces.plus]).filter(move |c| c.1 >= radius).map(move |c| (*c.0, e.room, e.frame.centre)))
        .collect()
}

/// A corner beside a doorway, of the sector it belongs to: hidden from outside the room, it is to be
/// looked into before the sector is swept
#[derive(Clone, Copy, Debug)]
struct Corner {
    at: V3,
    sector: usize,
    /// The place of the walk grid it can be seen from
    from: V3,
    seen: bool,
    /// Since when a team standing at `from` has been looking for it, and whether one did this tick
    tried: Option<f32>,
    asked: bool,
}

/// Every sector of the map and what is known of each: the mission's, shared by every team
#[derive(Clone, Debug)]
pub struct SweepMap {
    /// Where the searching teams are and are going
    pub(super) roads: super::roads::Roads,
    /// The places of the walk grid that terrorists are known to see
    pub(super) danger: super::danger::DangerMap,
    sectors: Vec<Sector>,
    /// The points of the grid the sectors are made of (a patch each), which sector holds each, and
    /// whether an operative has seen or walked it: a sector is swept when all of its points are
    points: Vec<V3>,
    owner: Vec<usize>,
    seen_pt: Vec<bool>,
    /// The points of each sector, and how many of them are seen
    members: Vec<Vec<usize>>,
    seen_n: Vec<usize>,
    states: Vec<SectorState>,
    /// The corners of the rooms (see `set_corners`), and those given up since the log last took them
    corners: Vec<Corner>,
    given: Vec<GivenUp>,
    /// Which team holds each sector as the one it is going to, and until when (see `CLAIM_FOR`):
    /// no other team picks it meanwhile
    claim: Vec<Option<(u32, f32)>>,
    /// par+: rainbow_ai
    /// How far each team's leader stands from where it is bound (`yields_room`)
    bound: std::collections::BTreeMap<u32, f32>,
    /// The sector a team stalled on, by sector: which team, and until when other teams leave it be
    stalled: Vec<Option<(u32, f32)>>,
    /// The doorways a team is going in by, as (team, portal): no other team begins an entry there
    doors: Vec<(u32, u32)>,
    /// The sectors each searching team can still reach by its own ways and means to sweep (not
    /// given up), as of its last pricing, by sector
    ways: Vec<(u32, Vec<bool>)>,
    /// The sectors a terrorist still up is seen in this tick: not swept while he is
    in_sight: Vec<usize>,
    /// Where a terrorist the known places tell of stands this tick, by sector (see `known`)
    known_at: Vec<(usize, V3)>,
    /// Since when each team has stood at the known place of its sector (team, sector, when)
    known_arrived: Vec<(u32, usize, f32)>,
    /// When an operative last stood in each sector (within `ARRIVE`, on its floor band), by sector:
    /// a revisit is done with a sector once someone has stood in it again
    walked_at: Vec<f32>,
    /// When an operative last stood at each point (within `ARRIVE`, on its floor band), by point: a
    /// revisit is done with a sector once every point of it that was never seen has been stood at again
    walked_pt: Vec<f32>,
    /// Where each terrorist an operative saw still up was last seen, and when, as (character, place, time)
    sightings: Vec<(usize, V3, f32)>,
    /// Where the last terrorist gunfire an operative heard came from (roughly), and when
    heard: Option<(V3, f32)>,
    /// Every one heard lately, as (place, when)
    shots: Vec<(V3, f32)>,
    /// The operatives of any team who fell under a search, oldest first
    falls: Vec<Fell>,
    /// The number (`Flying::id`) of the last thrown grenade the log has told of
    pub(super) thrown_told: u32,
    /// Whether a sector became hot this tick
    fresh: bool,
    /// Where the round of lines of sight goes on from
    cursor: usize,
    /// The lines of sight left this tick
    rays: u32,
    /// Whether a revisit stands at every point of a room again, seen or not (`Sim::search_mend`):
    /// without it, a room seen whole has nothing left to revisit and the pass is over at once
    walk_again: bool,
    /// The sectors swept since the log last took them
    told: Vec<Swept>,
    /// The house of each place of the walk grid, by place (see `houses::houses`): empty until told
    house: Vec<Option<u32>>,
    /// What the ordered search knows of each searching team, for the spread (see `post`)
    posts: Vec<Post>,
    door_ways: Ways,
}

/// A man within this of a doorway, on its floor, has used it
const AT_DOOR: f32 = 100.0;
/// A death within this of a doorway, on its floor, marks it
const DOOR_DEATH: f32 = 400.0;
/// How long (s) a death keeps the other men off a doorway
pub(super) const DOOR_FEAR: f32 = 120.0;

/// The houses' doorways, who has used them and who died by them
#[derive(Clone, Debug, Default)]
struct Ways {
    doors: Vec<Doorway>,
    /// (team, doorway) for each a man of the team has gone through
    went: Vec<(u32, usize)>,
    /// (team, doorway) for the one each team now means to go in by
    to: Vec<(u32, usize)>,
    /// The men on their feet at the last look
    up: Vec<usize>,
    /// Where and when a man of any team died
    dead: Vec<(V3, f32)>,
    /// The doorways a death marked this tick
    fresh: Vec<usize>,
}

/// One searching team as the others see it: the house it is sweeping or heading for, and how many
/// of its men are on their feet
#[derive(Clone, Copy, Debug)]
struct Post {
    team: u32,
    house: Option<u32>,
    men: usize,
}

impl SweepMap {
    /// The sectors of a grid's patches, one each and in their order, `open_room` saying which room
    /// (by the grid's number for it) is open to the sky
    pub fn from_patches(patches: &[Patch], open_room: impl Fn(u32) -> bool) -> SweepMap {
        let groups: Vec<Vec<usize>> = (0..patches.len()).map(|i| vec![i]).collect();
        SweepMap::from_groups(patches, &groups, open_room)
    }

    /// The sectors made of `groups` of the grid's patches (by number, every patch in one): a sector
    /// stands at the patch nearest the middle of its patches, and is the room of that patch
    pub fn from_groups(patches: &[Patch], groups: &[Vec<usize>], open_room: impl Fn(u32) -> bool) -> SweepMap {
        let mut owner = vec![0; patches.len()];
        let mut sectors = Vec::with_capacity(groups.len());
        for (s, g) in groups.iter().enumerate() {
            let n = g.len().max(1) as f32;
            let mid = [g.iter().map(|&i| patches[i].at[0]).sum::<f32>() / n, 0.0, g.iter().map(|&i| patches[i].at[2]).sum::<f32>() / n];
            let rep = g.iter().copied().min_by(|&a, &b| flat(patches[a].at, mid).total_cmp(&flat(patches[b].at, mid))).expect("a sector has a patch");
            for &i in g {
                owner[i] = s;
            }
            let p = patches[rep];
            sectors.push(Sector { at: p.at, room: p.room, node: p.node, open: open_room(p.room) });
        }
        let n = sectors.len();
        SweepMap { points: patches.iter().map(|p| p.at).collect(), owner, seen_pt: vec![false; patches.len()], members: groups.to_vec(), seen_n: vec![0; n], states: vec![SectorState::Unswept; n], corners: Vec::new(), given: Vec::new(), claim: vec![None; n], bound: Default::default(), stalled: vec![None; n], doors: Vec::new(), ways: Vec::new(), in_sight: Vec::new(), known_at: Vec::new(), known_arrived: Vec::new(), walked_at: vec![f32::NEG_INFINITY; n], walked_pt: vec![f32::NEG_INFINITY; patches.len()], sightings: Vec::new(), danger: Default::default(), roads: Default::default(), heard: None, shots: Vec::new(), falls: Vec::new(), thrown_told: 0, fresh: false, sectors, cursor: 0, rays: RAYS_PER_TICK, walk_again: false, told: Vec::new(), house: Vec::new(), posts: Vec::new(), door_ways: Ways::default() }
    }

    /// Give each corner (`room_corners`) to the sector of the nearest point of its room on its
    /// floor band. `stand` says from which walkable place it can be seen within a reach; a corner
    /// with none, or with no point of its room on its floor, is left out
    pub fn set_corners(&mut self, patches: &[Patch], corners: &[(V3, u32, V3)], mut stand: impl FnMut(V3, V3, f32) -> Option<V3>) {
        self.corners.clear();
        for &(at, room, door) in corners {
            let near = (0..patches.len())
                .filter(|&p| patches[p].room == room && (patches[p].at[1] - at[1]).abs() < BAND)
                .min_by(|&a, &b| flat(patches[a].at, at).total_cmp(&flat(patches[b].at, at)));
            let Some(sector) = near.map(|p| self.owner[p]) else { continue };
            if let Some(from) = stand(at, door, self.reach(sector)) {
                self.corners.push(Corner { at, sector, from, seen: false, tried: None, asked: false });
            }
        }
    }

    /// Every corner, with the place it is to be seen from and how far off that may be
    #[cfg(test)]
    pub(super) fn corner_places(&self) -> Vec<(V3, V3, f32)> {
        self.corners.iter().map(|c| (c.at, c.from, self.reach(c.sector))).collect()
    }

    /// How far a point or a corner of sector `s` is seen
    fn reach(&self, s: usize) -> f32 {
        if self.sectors[s].open { SEEN_REACH_OPEN } else { SEEN_REACH }
    }

    /// How many corners sector `s` has
    pub fn corners_of(&self, s: usize) -> usize {
        self.corners.iter().filter(|c| c.sector == s).count()
    }

    fn unseen_corners(&self, s: usize) -> impl Iterator<Item = &Corner> {
        self.corners.iter().filter(move |c| c.sector == s && !c.seen)
    }

    /// How many corners of sector `s` no one has looked into
    pub fn corners_left(&self, s: usize) -> usize {
        self.unseen_corners(s).count()
    }

    /// Whether corners are all that is left to see of sector `s` (a hot one is walked, not seen
    /// point by point)
    pub fn only_corners_left(&self, s: usize) -> bool {
        (self.is_hot(s) || self.seen_n[s] == self.members[s].len()) && self.corners_left(s) > 0
    }

    /// The first corner of sector `s` not looked into that is to be seen from `stand`
    pub fn corner_at(&self, s: usize, stand: V3) -> Option<V3> {
        self.unseen_corners(s).find(|c| flat(c.from, stand) <= 1.0).map(|c| c.at)
    }

    /// Team `by` stands at `stand`, looking for the corners of sector `s` to be seen from there:
    /// one try each, `LISTEN_FOR` long, and then they count as looked into (not while a terrorist
    /// still up is in sight in the sector). Whether they were given up
    pub fn try_corner(&mut self, s: usize, stand: V3, now: f32, by: u32) -> bool {
        if self.in_sight.contains(&s) {
            return false;
        }
        let mut over = Vec::new();
        for (k, c) in self.corners.iter_mut().enumerate() {
            if c.sector == s && !c.seen && flat(c.from, stand) <= 1.0 {
                c.asked = true;
                if now - *c.tried.get_or_insert(now) >= LISTEN_FOR {
                    over.push(k);
                }
            }
        }
        for &k in &over {
            self.give_up(k, now, by, "unseen");
        }
        !over.is_empty()
    }

    /// Every corner of sector `s` not looked into counts as looked into from now on (a search never
    /// fails to end over a corner): the team that was to see them could not (`why`)
    pub fn give_up_corners(&mut self, s: usize, now: f32, by: u32, why: &'static str) {
        for k in 0..self.corners.len() {
            if self.corners[k].sector == s && !self.corners[k].seen {
                self.give_up(k, now, by, why);
            }
        }
    }

    /// `give_up_corners` of sector `s`, when there is one
    pub fn give_up_corners_of(&mut self, s: Option<usize>, now: f32, by: u32, why: &'static str) {
        if let Some(s) = s {
            self.give_up_corners(s, now, by, why);
        }
    }

    fn give_up(&mut self, k: usize, now: f32, by: u32, why: &'static str) {
        let c = self.corners[k];
        self.given.push(GivenUp { sector: c.sector, at: c.at, by, why });
        self.corners[k].seen = true;
        self.complete(c.sector, now, by, "given", c.from);
    }

    /// The corners given up since the last call, in the order they were
    pub fn take_given(&mut self) -> Vec<GivenUp> {
        std::mem::take(&mut self.given)
    }

    /// The houses of the walk grid's places (see `houses::houses`)
    pub fn set_houses(&mut self, house: Vec<Option<u32>>) {
        self.house = house;
    }

    /// The house of the walk grid's place `node`
    pub fn house_at(&self, node: u32) -> Option<u32> {
        self.house.get(node as usize).copied().flatten()
    }

    /// The house sector `s` is in: none for one open to the sky
    pub fn house_of(&self, s: usize) -> Option<u32> {
        let sector = &self.sectors[s];
        (!sector.open).then(|| self.house.get(sector.node as usize).copied().flatten()).flatten()
    }

    pub fn set_doorways(&mut self, doors: Vec<Doorway>) {
        self.door_ways.doors = doors;
    }

    pub fn doorways(&self) -> &[Doorway] {
        &self.door_ways.doors
    }

    /// A man of `team` stands at `at`
    pub fn pass(&mut self, team: u32, at: V3) {
        let ways = &mut self.door_ways;
        for d in 0..ways.doors.len() {
            if ways.doors[d].near(at, AT_DOOR) && !ways.went.contains(&(team, d)) {
                ways.went.push((team, d));
            }
        }
    }

    /// The doorway `team` now means to go in by, or none
    pub fn intend(&mut self, team: u32, door: Option<usize>) {
        self.door_ways.to.retain(|w| w.0 != team);
        self.door_ways.to.extend(door.map(|d| (team, d)));
    }

    /// The doorways other teams than `team` have gone through or mean to, in order
    pub fn used_by_others(&self, team: u32) -> Vec<usize> {
        let ways = &self.door_ways;
        (0..ways.doors.len()).filter(|&d| ways.went.iter().chain(&ways.to).any(|&(t, door)| door == d && t != team)).collect()
    }

    /// Man `slot` of a searching team is at `at`, on his feet (`up`) or not. One who was and is no
    /// longer has died there
    pub fn man(&mut self, slot: usize, up: bool, at: V3, now: f32) {
        let ways = &mut self.door_ways;
        let was = ways.up.iter().position(|&s| s == slot);
        match (was, up) {
            (None, true) => ways.up.push(slot),
            (Some(k), false) => {
                ways.up.swap_remove(k);
                ways.dead.push((at, now));
                ways.fresh.extend((0..ways.doors.len()).filter(|&d| ways.doors[d].near(at, DOOR_DEATH)));
            }
            _ => {}
        }
    }

    /// The doorways a man of any team died by in the last `DOOR_FEAR` seconds, in order
    pub fn killed(&self, now: f32) -> Vec<usize> {
        let ways = &self.door_ways;
        (0..ways.doors.len()).filter(|&d| ways.dead.iter().any(|&(at, t)| now - t < DOOR_FEAR && ways.doors[d].near(at, DOOR_DEATH))).collect()
    }

    /// The doorways a death marked since the tick began
    pub fn fresh_falls(&self) -> &[usize] {
        &self.door_ways.fresh
    }

    /// Team `team`, of `men` on their feet, sweeps or heads for house `house` (or none)
    pub fn post(&mut self, team: u32, house: Option<u32>, men: usize) {
        self.posts.retain(|p| p.team != team);
        self.posts.push(Post { team, house, men });
    }

    /// The teams that team `team`, of `men`, keeps away from: every other searching team, but not
    /// one down to its last man when `team` has two or more (the sector he holds stays his: `claim`)
    fn keeping_off(&self, team: u32, men: usize) -> impl Iterator<Item = &Post> {
        self.posts.iter().filter(move |p| p.team != team && !(p.men == 1 && men >= 2))
    }

    /// Whether sector `s` is within `SPREAD`, on its floor band, of the sector team `other` goes to
    fn beside(&self, other: u32, s: usize) -> bool {
        let at = self.sectors[s].at;
        self.claim.iter().enumerate().any(|(c, held)| held.is_some_and(|(t, _)| t == other) && flat(self.sectors[c].at, at) < SPREAD && (self.sectors[c].at[1] - at[1]).abs() < BAND)
    }

    /// How many teams that team `team` keeps away from are at sector `s`: in its house (unless that
    /// is `own`, the house the team is in) or going to a sector beside it
    pub fn crowd(&self, team: u32, men: usize, own: Option<u32>, s: usize) -> usize {
        let house = self.house_of(s).filter(|&h| Some(h) != own);
        self.keeping_off(team, men).filter(|p| (house.is_some() && p.house == house) || self.beside(p.team, s)).count()
    }

    /// Whether sector `s` is in a house that a team which team `team`, of `men`, keeps away from
    /// is in or going to: one team a house
    pub fn house_taken(&self, team: u32, men: usize, s: usize) -> bool {
        self.house_of(s).is_some_and(|h| self.keeping_off(team, men).any(|p| p.house == Some(h)))
    }

    /// How many of those teams go to a sector beside `s`
    pub fn beside_teams(&self, team: u32, men: usize, s: usize) -> usize {
        self.keeping_off(team, men).filter(|p| self.beside(p.team, s)).count()
    }

    /// The sectors the known places put a terrorist in this tick
    pub fn known_sectors(&self) -> Vec<usize> {
        self.known_at.iter().map(|k| k.0).collect()
    }

    /// A dev line about sector `s` (nothing in the game reads it): its state, who claims or
    /// stalled on it, and which searching teams can still reach it by their last pricing
    pub fn describe_sector(&self, s: usize) -> String {
        if s >= self.sectors.len() {
            return format!("no sector {s}");
        }
        let state = match self.states[s] {
            SectorState::Unswept => "unswept".to_string(),
            SectorState::Swept { at, by } => format!("swept at {at:.0} s by team {by}"),
            SectorState::Hot { since } => format!("hot since {since:.0} s"),
        };
        let mut line = format!("sector {s} (room {}): {state}", self.sectors[s].room);
        if let Some((team, until)) = self.claim[s] {
            line += &format!(", claimed by team {team} until {until:.0}");
        }
        if let Some((team, until)) = self.stalled[s] {
            line += &format!(", stalled by team {team} until {until:.0}");
        }
        if !self.ways.is_empty() {
            let (y, n): (Vec<_>, Vec<_>) = self.ways.iter().partition(|(_, reach)| reach.get(s).copied().unwrap_or(false));
            let yes: Vec<u32> = y.iter().map(|(t, _)| *t).collect();
            let no: Vec<u32> = n.iter().map(|(t, _)| *t).collect();
            line += &format!(", reached by teams {yes:?}, not by {no:?}");
        }
        line
    }

    /// The sector that holds grid patch `patch`
    pub fn sector_of_patch(&self, patch: usize) -> Option<usize> {
        self.owner.get(patch).copied()
    }

    /// The points sector `s` is made of
    pub fn points_of(&self, s: usize) -> Vec<V3> {
        self.members[s].iter().map(|&p| self.points[p]).collect()
    }

    /// How many points sector `s` is made of
    pub fn weight(&self, s: usize) -> usize {
        self.members[s].len()
    }

    /// Point `p` is seen at `now` by team `by`: and its sector swept when every point and corner of it
    /// is (not while a terrorist still up is in sight in it, nor when it is hot: that one is swept by
    /// walking in). Whether that swept it.
    /// Whether marking point `p` seen could change anything (so a line need be looked for)
    fn can_mark(&self, p: usize) -> bool {
        let s = self.owner[p];
        !self.in_sight.contains(&s) && (!self.seen_pt[p] || self.states[s] == SectorState::Unswept)
    }

    fn mark(&mut self, p: usize, now: f32, by: u32, how: &'static str, from: V3) -> bool {
        let s = self.owner[p];
        if self.in_sight.contains(&s) {
            return false;
        }
        if !self.seen_pt[p] {
            self.seen_pt[p] = true;
            self.seen_n[s] += 1;
        }
        self.complete(s, now, by, how, from)
    }

    /// Sweep sector `s` if nothing of it is left to see. Whether that swept it
    fn complete(&mut self, s: usize, now: f32, by: u32, how: &'static str, from: V3) -> bool {
        if self.states[s] == SectorState::Unswept && !self.in_sight.contains(&s) && self.seen_n[s] == self.members[s].len() && self.corners_left(s) == 0 {
            self.states[s] = SectorState::Swept { at: now, by };
            self.told.push(Swept { sector: s, how, from, by });
            return true;
        }
        false
    }

    /// Sector `s` is hot: a terrorist still up is seen there at `now`. It is searched again, swept or
    /// not, before anything else; it is not swept this tick, by walking or by sight, and after it only
    /// by walking. Whether it had been swept.
    pub fn hot(&mut self, s: usize, now: f32) -> bool {
        let was = matches!(self.states[s], SectorState::Swept { .. });
        self.fresh |= !self.is_hot(s);
        self.states[s] = SectorState::Hot { since: now };
        if !self.in_sight.contains(&s) {
            self.in_sight.push(s);
        }
        was
    }

    /// The known places (the last few terrorists, a setting) tell of a terrorist standing at `at`
    /// in sector `s` this tick: a team sent there goes to him, not to the sector's own point
    pub fn known(&mut self, s: usize, at: V3) {
        if !self.known_at.iter().any(|k| k.0 == s) {
            self.known_at.push((s, at));
        }
    }

    /// Where the known places put a terrorist in sector `s`, if they do
    pub fn known_place(&self, s: usize) -> Option<V3> {
        self.known_at.iter().find(|k| k.0 == s).map(|k| k.1)
    }

    /// Since when team `team` has stood at the known place of sector `s` (now, the first time asked)
    pub fn arrived_at_known(&mut self, team: u32, s: usize, now: f32) -> f32 {
        match self.known_arrived.iter().find(|k| k.0 == team && k.1 == s) {
            Some(k) => k.2,
            None => {
                self.known_arrived.push((team, s, now));
                now
            }
        }
    }

    /// The team is no longer at a known place
    pub fn left_known(&mut self, team: u32) {
        self.known_arrived.retain(|k| k.0 != team);
    }

    /// Whether a sector became hot this tick
    pub fn fresh_hot(&self) -> bool {
        self.fresh
    }

    /// Whether sector `s` is hot
    pub fn is_hot(&self, s: usize) -> bool {
        matches!(self.states[s], SectorState::Hot { .. })
    }

    /// Every point of sector `s` is seen at `now` by team `by`, as a look from its doorway sees a room
    #[cfg(test)]
    pub fn see_whole(&mut self, s: usize, now: f32, by: u32) {
        self.look_into_corners(s);
        for p in self.members[s].clone() {
            self.mark(p, now, by, "look", self.sectors[s].at);
        }
    }

    /// A revisit stands at every point of a room again, seen or not (see `walk_again`)
    pub fn set_walk_again(&mut self, on: bool) {
        self.walk_again = on;
    }

    /// Whether an operative has stood in sector `s` after `since`: at each of its points, or with
    /// `walk_again` off at each point no one has seen
    pub fn walked_since(&self, s: usize, since: f32) -> bool {
        self.members[s].iter().all(|&p| self.walked_pt[p] > since || (self.seen_pt[p] && !self.walk_again))
    }

    /// Where a team goes in sector `s`: its point, or on a revisit pass begun at `since` the first of
    /// its points not stood at since and never seen (the walk through a room that looks in the corners
    /// no one saw), or with `walk_again` the first not stood at since, seen or not
    pub fn goal(&self, s: usize, since: Option<f32>) -> V3 {
        self.goal_from(s, since, self.sectors[s].at)
    }

    /// Whether `point` is still a point of sector `s` that no one has seen
    pub fn is_unseen_point(&self, s: usize, point: V3) -> bool {
        self.members[s].iter().any(|&p| !self.seen_pt[p] && flat(self.points[p], point) <= 1.0) || self.corner_at(s, point).is_some()
    }

    /// As `goal`, the first pass of a room going to the unseen point nearest `from`
    pub fn goal_from(&self, s: usize, since: Option<f32>, from: V3) -> V3 {
        // A terrorist the known places tell of is gone to where he stands
        if let Some(&(_, at)) = self.known_at.iter().find(|k| k.0 == s) {
            return at;
        }
        let nearest = |a: &V3, b: &V3| flat(*a, from).total_cmp(&flat(*b, from));
        let pick = match since {
            Some(t) => self.members[s].iter().copied().find(|&p| self.walked_pt[p] <= t && (self.walk_again || !self.seen_pt[p])).map(|p| self.points[p]),
            // The first pass over a room goes on to the unseen point nearest `from`, then to where an
            // unseen corner of it can be seen
            None => {
                let point = (self.states[s] == SectorState::Unswept).then(|| self.members[s].iter().filter(|&&p| !self.seen_pt[p]).map(|&p| self.points[p]).min_by(nearest)).flatten();
                point.or_else(|| (!matches!(self.states[s], SectorState::Swept { .. })).then(|| self.unseen_corners(s).map(|c| c.from).min_by(nearest)).flatten())
            }
        };
        pick.unwrap_or(self.sectors[s].at)
    }

    /// The sectors a revisit goes to: every one swept, those with a place only ever looked at before
    /// those walked all over, in each the one longest since swept or stood in first (the lower sector
    /// on a tie)
    pub fn revisit_order(&self) -> Vec<usize> {
        let mut out: Vec<(usize, bool, f32)> = (0..self.len())
            .filter_map(|s| match self.states[s] {
                SectorState::Swept { at, .. } => Some((s, self.members[s].iter().all(|&p| self.walked_pt[p] > f32::NEG_INFINITY), at.max(self.walked_at[s]))),
                _ => None,
            })
            .collect();
        out.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)));
        out.into_iter().map(|(s, _, _)| s).collect()
    }

    /// An operative saw terrorist `npc`, still up, at `at` at `now`
    pub fn saw(&mut self, npc: usize, at: V3, now: f32) {
        self.sightings.retain(|c| c.0 != npc);
        self.sightings.push((npc, at, now));
    }

    /// Where each terrorist seen by any team was last seen, as (character, place, when)
    pub fn sightings(&self) -> &[(usize, V3, f32)] {
        &self.sightings
    }

    /// An operative fell at `at`, shot from `from` by terrorist `shooter` where that is known
    pub fn fell(&mut self, who: usize, at: V3, from: Option<V3>, shooter: Option<usize>, now: f32) {
        self.falls.push(Fell { who, at, from, shooter, t: now });
    }

    pub fn falls(&self) -> &[Fell] {
        &self.falls
    }

    /// Whether anyone has seen or walked a point that `inside` takes; so of a place with no point of the search at all
    pub fn looked_into(&self, inside: impl Fn(V3) -> bool) -> bool {
        let mut none = true;
        for (k, (&p, &seen)) in self.points.iter().zip(&self.seen_pt).enumerate() {
            if inside(p) {
                if seen || matches!(self.states[self.owner[k]], SectorState::Swept { .. }) {
                    return true;
                }
                none = false;
            }
        }
        none
    }

    /// Where a terrorist's gunfire was last heard from
    pub fn heard_at(&self) -> Option<V3> {
        self.heard.map(|h| h.0)
    }

    /// An operative heard a terrorist's gunfire from about `at` at `now`
    pub fn heard_shot(&mut self, at: V3, now: f32) {
        self.heard = Some((at, now));
        self.shots.retain(|s| now - s.1 < super::danger::DANGER_FOR);
        self.shots.push((at, now));
    }

    /// Whether gunfire was heard lately (`DANGER_FOR`) from a place `inside` takes
    pub fn heard_lately(&self, now: f32, inside: impl Fn(V3) -> bool) -> bool {
        self.shots.iter().any(|s| now - s.1 < super::danger::DANGER_FOR && inside(s.0))
    }

    /// Whether a terrorist the search knows of (`known`) is at a place `inside` takes
    pub fn known_inside(&self, inside: impl Fn(V3) -> bool) -> bool {
        self.known_at.iter().any(|k| inside(k.1))
    }

    /// The latest place a terrorist still up (`up` says which are) was seen at, or terrorist gunfire was
    /// heard from, by any operative, with when and how (`seen` or `heard`): with one terrorist left,
    /// where he was last known to be
    pub fn last_known(&self, up: impl Fn(usize) -> bool) -> Option<(V3, f32, &'static str)> {
        let seen = self.sightings.iter().filter(|c| up(c.0)).max_by(|a, b| a.2.total_cmp(&b.2)).map(|c| (c.1, c.2, "seen"));
        let heard = self.heard.map(|(at, t)| (at, t, "heard"));
        match (seen, heard) {
            (Some(s), Some(h)) => Some(if h.1 > s.1 { h } else { s }),
            (s, h) => s.or(h),
        }
    }

    /// The sector nearest `at` along the floor, of those on its floor band, within `NEAREST_REACH`
    pub fn nearest(&self, at: V3) -> Option<usize> {
        (0..self.len())
            .filter(|&s| (self.sectors[s].at[1] - at[1]).abs() < BAND)
            .map(|s| (s, flat(self.sectors[s].at, at)))
            .filter(|&(_, d)| d <= NEAREST_REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(s, _)| s)
    }

    /// Sector `s` was known to hold a terrorist at `since`: if it has been swept since, it is to be
    /// searched again (whether it was)
    pub fn reopen(&mut self, s: usize, since: f32) -> bool {
        match self.states[s] {
            SectorState::Swept { at, .. } if at <= since => {
                self.states[s] = SectorState::Unswept;
                for &p in &self.members[s] {
                    self.seen_pt[p] = false;
                }
                self.seen_n[s] = 0;
                for c in self.corners.iter_mut().filter(|c| c.sector == s) {
                    (c.seen, c.tried) = (false, None);
                }
                true
            }
            _ => false,
        }
    }

    /// Who holds sector `s`, and until when
    #[cfg(test)]
    pub fn claim_of(&self, s: usize) -> Option<(u32, f32)> {
        self.claim[s]
    }

    /// Which team last stalled on sector `s`, and till when its mark keeps the others off
    #[cfg(test)]
    pub fn stall_mark(&self, s: usize) -> Option<(u32, f32)> {
        self.stalled[s]
    }

    /// Team `team` stalled on sector `s`: the other teams do not pick it until `until` (what stopped
    /// one team there, a way that is not open or a spot that cannot be got to, stops the next too)
    pub fn stalled_on(&mut self, s: usize, team: u32, until: f32) {
        if let Some(c) = self.stalled.get_mut(s) {
            *c = Some((team, until));
        }
    }

    /// Team `team` is going to `target` (or nowhere), its hold on it lasting until `until`: whatever
    /// else it held is let go
    pub fn hold(&mut self, team: u32, target: Option<usize>, until: f32) {
        for c in self.claim.iter_mut() {
            if c.is_some_and(|(t, _)| t == team) {
                *c = None;
            }
        }
        if let Some(s) = target.filter(|&s| s < self.claim.len()) {
            self.claim[s] = Some((team, until));
        }
    }

    /// Only the teams in `searching` hold anything: a team whose search ended lets go of its sector
    /// and its doorway
    pub fn keep_only(&mut self, searching: &[u32]) {
        for c in self.claim.iter_mut() {
            if c.is_some_and(|(t, _)| !searching.contains(&t)) {
                *c = None;
            }
        }
        self.doors.retain(|(t, _)| searching.contains(t));
        self.posts.retain(|p| searching.contains(&p.team));
        self.roads.keep(searching);
        self.door_ways.went.retain(|w| searching.contains(&w.0));
        self.door_ways.to.retain(|w| searching.contains(&w.0));
        self.ways.retain(|(t, _)| searching.contains(t));
    }

    /// What team `team` can reach by its own ways and still means to sweep, by sector
    pub fn set_ways(&mut self, team: u32, reach: Vec<bool>) {
        self.ways.retain(|(t, _)| *t != team);
        self.ways.push((team, reach));
    }

    /// How many sectors not swept that team `team` cannot sweep (`cannot`) another searching team
    /// can still reach and means to: those are left to it
    pub fn left_to_others(&self, team: u32, cannot: impl Fn(usize) -> bool) -> usize {
        (0..self.len())
            .filter(|&s| !matches!(self.states[s], SectorState::Swept { .. }) && cannot(s)
                && self.ways.iter().any(|(t, reach)| *t != team && reach.get(s).copied().unwrap_or(false)))
            .count()
    }

    /// Team `team` goes in by doorway `portal` (or by none): whatever doorway it had is let go
    pub fn enter(&mut self, team: u32, portal: Option<u32>) {
        self.doors.retain(|(t, _)| *t != team);
        if let Some(p) = portal {
            self.doors.push((team, p));
        }
    }

    /// Whether a team other than `team` is going in by doorway `portal`
    pub fn door_taken(&self, portal: u32, team: u32) -> bool {
        self.doors.iter().any(|&(t, p)| p == portal && t != team)
    }

    pub fn len(&self) -> usize {
        self.sectors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sectors.is_empty()
    }

    pub fn sector(&self, s: usize) -> &Sector {
        &self.sectors[s]
    }

    pub fn state(&self, s: usize) -> SectorState {
        self.states[s]
    }

    /// How many sectors are swept
    pub fn swept_count(&self) -> usize {
        self.states.iter().filter(|s| matches!(s, SectorState::Swept { .. })).count()
    }

    /// The sector of the grid that holds `feet`, if the grid has one there
    #[cfg(test)]
    pub fn sector_of(&self, nav: &crate::net::tactics::Navigation, sim: &crate::sim::Sim, feet: V3) -> Option<usize> {
        nav.patch_at(sim, feet).and_then(|p| self.sector_of_patch(p))
    }

    /// Sector `s` was walked at `now` by team `by`: swept, if it was not. A sector with a terrorist
    /// in sight in it this tick stays as it is.
    pub fn walked(&mut self, s: usize, now: f32, by: u32) {
        self.walked_at[s] = now;
        for &p in &self.members[s] {
            self.walked_pt[p] = now;
        }
        self.look_into_corners(s);
        self.sweep(s, now, by, "walk", self.sectors[s].at);
    }

    /// Sector `s` was seen at `now` by team `by`
    pub fn seen(&mut self, s: usize, now: f32, by: u32) {
        self.look_into_corners(s);
        self.sweep(s, now, by, "look", self.sectors[s].at);
    }

    /// Every corner of sector `s` counts as looked into
    fn look_into_corners(&mut self, s: usize) {
        for c in self.corners.iter_mut().filter(|c| c.sector == s) {
            c.seen = true;
        }
    }

    fn sweep(&mut self, s: usize, now: f32, by: u32, how: &'static str, from: V3) {
        if matches!(self.states[s], SectorState::Unswept | SectorState::Hot { .. }) && !self.in_sight.contains(&s) {
            self.states[s] = SectorState::Swept { at: now, by };
            self.told.push(Swept { sector: s, how, from, by });
        }
    }

    /// An operative of team `by` stands at `feet`: every sector within `ARRIVE` of it, flat, and on
    /// its floor band is walked (a hot one too, when no terrorist is in sight in it). How many were
    /// swept by it.
    pub fn sweep_near(&mut self, feet: V3, now: f32, by: u32) -> usize {
        self.sweep_near_seen(feet, feet, now, by, |_, _| true)
    }

    /// As `sweep_near`, where a point or a sector is walked only when `clear` says a line joins
    /// the operative's `eye` and it, a little above its floor: one behind a wall or a shut door
    /// beside him is not seen by walking past
    pub fn sweep_near_seen(&mut self, feet: V3, eye: V3, now: f32, by: u32, mut clear: impl FnMut(V3, V3) -> bool) -> usize {
        let mut swept = 0;
        let mut seen = |at: V3| clear(eye, [at[0], at[1] + LOOK_UP, at[2]]);
        // The points walked past are seen
        for p in 0..self.points.len() {
            let at = self.points[p];
            // (stood at only with an eye on it, or on the very spot: what a wall hides is not searched)
            if flat(at, feet) <= ARRIVE && (at[1] - feet[1]).abs() < BAND && now - self.walked_pt[p] >= STOOD_AGAIN && (flat(at, feet) <= ON_IT || seen(at)) {
                self.walked_pt[p] = now;
            }
            if flat(at, feet) <= WALKED_NEAR && (at[1] - feet[1]).abs() < BAND && self.can_mark(p) && seen(at) && self.mark(p, now, by, "walk", feet) {
                swept += 1;
            }
        }
        // The corners walked past are looked into, by the same rule as the points
        for k in 0..self.corners.len() {
            let c = self.corners[k];
            if !c.seen && !self.in_sight.contains(&c.sector) && flat(c.at, feet) <= WALKED_NEAR && (c.at[1] - feet[1]).abs() < BAND && seen(c.at) {
                self.corners[k].seen = true;
                if self.complete(c.sector, now, by, "walk", feet) {
                    swept += 1;
                }
            }
        }
        for s in 0..self.sectors.len() {
            let at = self.sectors[s].at;
            if flat(at, feet) <= ARRIVE && (at[1] - feet[1]).abs() < BAND {
                self.walked_at[s] = now;
                // (a room is swept by all its points being seen, not by coming to its middle: only a hot one
                // is, and one of a single point, which coming to it is all there is to see of)
                let lone = self.members[s].len() == 1 && self.states[s] == SectorState::Unswept;
                if (lone || matches!(self.states[s], SectorState::Hot { .. })) && self.corners_left(s) == 0 && !self.in_sight.contains(&s) && seen(at) {
                    self.sweep(s, now, by, "walk", feet);
                    swept += 1;
                }
            }
        }
        swept
    }

    /// The sectors swept since the last call, in the order they were (see `Swept`)
    pub fn take_swept(&mut self) -> Vec<Swept> {
        std::mem::take(&mut self.told)
    }

    /// A new tick: the lines of sight start over
    pub fn begin_tick(&mut self) {
        self.rays = RAYS_PER_TICK;
        self.in_sight.clear();
        self.known_at.clear();
        self.fresh = false;
        self.door_ways.fresh.clear();
        // A try at a corner broken off starts over
        for c in &mut self.corners {
            if !std::mem::take(&mut c.asked) {
                c.tried = None;
            }
        }
    }

    /// Operatives of team `by` look round: each of `viewers` (an eye and the way it faces, degrees)
    /// sees the points and corners in its cone within reach, when `clear` says a line joins the eye
    /// and the place a little above its floor. The tick's lines are shared by every team, and the
    /// round of places goes on next tick from where it stopped. How many sectors were swept.
    pub fn look(&mut self, viewers: &[(V3, f32)], now: f32, by: u32, mut clear: impl FnMut(V3, V3) -> bool) -> usize {
        let points = self.points.len();
        let n = points + self.corners.len();
        let mut swept = 0;
        // No line left this tick: the round stays where it is for the team that looks next
        if self.rays == 0 || n == 0 {
            return 0;
        }
        for step in 0..n {
            // (the round goes over the points and then the corners)
            let p = (self.cursor + step) % n;
            let (s, at, done) = match p.checked_sub(points) {
                None => (self.owner[p], self.points[p], self.seen_pt[p]),
                Some(k) => (self.corners[k].sector, self.corners[k].at, self.corners[k].seen),
            };
            // (a hot sector is only swept by walking it)
            if done || self.states[s] != SectorState::Unswept || self.in_sight.contains(&s) {
                continue;
            }
            let point = [at[0], at[1] + LOOK_UP, at[2]];
            let reach = self.reach(s);
            let near: Vec<V3> = viewers.iter().filter(|(eye, yaw)| {
                let to = sub(point, *eye);
                let d = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
                d <= reach && angle_between(*yaw, yaw_of(to)).abs() <= SEEN_HALF_CONE
            }).map(|(eye, _)| *eye).collect();
            for eye in near {
                if self.rays == 0 {
                    self.cursor = p;
                    return swept;
                }
                self.rays -= 1;
                if clear(eye, point) {
                    let done = match p.checked_sub(points) {
                        None => self.mark(p, now, by, "look", eye),
                        Some(k) => {
                            self.corners[k].seen = true;
                            self.complete(s, now, by, "look", eye)
                        }
                    };
                    swept += usize::from(done);
                    break;
                }
            }
        }
        swept
    }
}

/// The sectors of a grid as rooms: groups of its patches (by number, every patch in one). Per floor
/// (patches `BAND` or more apart in height are on different floors), a room grows from the point
/// nearest the middle of those not yet in one, taking those within `ROOM_RADIUS` of it that a line
/// joins (`clear`, between points a little above the floor) and that no door separates (`door`, by
/// the two patches' rooms: a door always splits); then each room of `TINY_ROOM` points or fewer joins
/// the nearest room next to it across an edge that is no door, if there is one. In patch order.
pub fn grow_rooms(patches: &[Patch], mut clear: impl FnMut(V3, V3) -> bool, door: impl Fn(u32, u32) -> bool) -> Vec<Vec<usize>> {
    let up = |i: usize| [patches[i].at[0], patches[i].at[1] + LOOK_UP, patches[i].at[2]];
    let level = |a: usize, b: usize| (patches[a].at[1] - patches[b].at[1]).abs() < BAND;
    let mut free: Vec<bool> = vec![true; patches.len()];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    while let Some(first) = free.iter().position(|&f| f) {
        // The unassigned points on the first one's floor
        let mut floor: Vec<usize> = (0..patches.len()).filter(|&i| free[i] && level(i, first)).collect();
        while !floor.is_empty() {
            let n = floor.len() as f32;
            let mid = [floor.iter().map(|&i| patches[i].at[0]).sum::<f32>() / n, 0.0, floor.iter().map(|&i| patches[i].at[2]).sum::<f32>() / n];
            let seed = floor.iter().copied().min_by(|&a, &b| flat(patches[a].at, mid).total_cmp(&flat(patches[b].at, mid))).expect("a point is left");
            let mut group = vec![seed];
            for &i in floor.iter().filter(|&&i| i != seed) {
                if flat(patches[i].at, patches[seed].at) <= ROOM_RADIUS && level(i, seed) && !door(patches[i].room, patches[seed].room) && clear(up(seed), up(i)) {
                    group.push(i);
                }
            }
            for &i in &group {
                free[i] = false;
            }
            floor.retain(|&i| free[i]);
            group.sort_unstable();
            groups.push(group);
        }
    }
    // Tiny rooms join the nearest neighbour across an edge that is no door
    let mut s = 0;
    while s < groups.len() {
        if groups[s].len() > TINY_ROOM {
            s += 1;
            continue;
        }
        let mut best: Option<(usize, f32)> = None;
        for t in (0..groups.len()).filter(|&t| t != s) {
            for &a in &groups[s] {
                for &b in &groups[t] {
                    let d = flat(patches[a].at, patches[b].at);
                    if d <= NEIGHBOUR_REACH && level(a, b) && !door(patches[a].room, patches[b].room) && best.is_none_or(|(_, bd)| d < bd) && clear(up(a), up(b)) {
                        best = Some((t, d));
                    }
                }
            }
        }
        match best {
            Some((t, _)) => {
                let tiny = groups.remove(s);
                let t = if t > s { t - 1 } else { t };
                groups[t].extend(tiny);
                groups[t].sort_unstable();
            }
            None => s += 1,
        }
    }
    groups
}

/// How a team tells that its leader has stopped making headway: by how far the leader has moved
/// since it last did, never by how near it is to where it means to go
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Progress {
    last: V3,
    at: f32,
    /// The places that counted as progress, with when (the oldest overwritten): `note_new` counts only
    /// a place not near one of these for `TRAIL_FOR`
    trail: [(V3, f32); 6],
    next: usize,
}

/// How long (s) a place that counted as progress stays one a leader coming back to it does not count at (ours)
pub const TRAIL_FOR: f32 = 30.0;

impl Progress {
    pub fn new(leader: V3, now: f32) -> Progress {
        Progress { last: leader, at: now, trail: [(leader, now); 6], next: 1 }
    }

    /// The leader is at `leader`: whether it has moved `PROGRESS_STEP` since it last counted as
    /// moving, which starts the clock again
    pub fn note(&mut self, leader: V3, now: f32) -> bool {
        // Along the floor only: a leader falling is not getting anywhere
        let d = sub(leader, self.last);
        if (d[0] * d[0] + d[2] * d[2]).sqrt() >= PROGRESS_STEP {
            *self = Progress { last: leader, at: now, ..*self };
            self.push(leader, now);
            true
        } else {
            false
        }
    }

    /// As `note`, but a step back into a place that counted within `TRAIL_FOR` does not count: a leader
    /// that goes back and forth over the same ground is not making headway, however far it moves
    pub fn note_new(&mut self, leader: V3, now: f32) -> bool {
        let d = sub(leader, self.last);
        if (d[0] * d[0] + d[2] * d[2]).sqrt() < PROGRESS_STEP {
            return false;
        }
        let been = self.trail.iter().any(|&(at, t)| now - t < TRAIL_FOR && {
            let e = sub(leader, at);
            (e[0] * e[0] + e[2] * e[2]).sqrt() < PROGRESS_STEP
        });
        if been {
            return false;
        }
        *self = Progress { last: leader, at: now, ..*self };
        self.push(leader, now);
        true
    }

    fn push(&mut self, at: V3, now: f32) {
        self.trail[self.next % self.trail.len()] = (at, now);
        self.next += 1;
    }

    /// The clock starts over: the team is busy with something that has its own limits
    pub fn hold(&mut self, now: f32) {
        self.at = now;
    }

    /// Whether `STALL_AFTER` has passed with no progress, a team that is `busy` never being stalled
    pub fn stalled(&self, now: f32, busy: bool) -> bool {
        !busy && now - self.at >= STALL_AFTER
    }
}

/// What the pick came to
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    /// Go to sector `s`, which costs `cost` to walk to, for this reason
    Go { s: usize, cost: f32, reason: &'static str },
    /// Sectors are left but none can be gone to now
    NoRoute,
    /// Every sector is swept
    Swept,
}

/// The sector team `team` goes to next at `now`: a hot one first (a terrorist was seen there), the
/// cheapest of them, else the cheapest of those not swept, of those that a way leads to (`cost_at`
/// gives a sector's cost by its grid node, infinite for none), skipping those in `cooled` (team,
/// sector, until when) for this team and those another team holds, a sector near where another team
/// goes costing `SPREAD_COST` more for each such team; the lower sector on a tie. The cost it says
/// is the walk's.
pub fn pick(map: &SweepMap, team: u32, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> Pick {
    pick_from(map, team, None, cost_at, now, cooled)
}

/// As `pick`, with the team at `from`: of the sectors not hot, only the `SHORTLIST` nearest by
/// straight line (a floor between adding `FLOOR_PENALTY`) are priced by their way, and the cheapest of
/// those goes; with no `from`, all of them are
pub fn pick_from(map: &SweepMap, team: u32, from: Option<V3>, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> Pick {
    let mut best: Option<(usize, f32, f32)> = None;
    let mut priced: Vec<(usize, f32, f32, f32)> = Vec::new();
    let mut hot: Option<(usize, f32)> = None;
    let mut left = false;
    // Where the other teams are going
    let others: Vec<V3> = (0..map.len()).filter(|&c| map.claim[c].is_some_and(|(t, _)| t != team)).map(|c| map.sectors[c].at).collect();
    for s in 0..map.len() {
        if matches!(map.states[s], SectorState::Swept { .. }) {
            continue;
        }
        left = true;
        if !free_for(map, team, s, now, cooled) {
            continue;
        }
        let cost = cost_at(map.sectors[s].node);
        if !cost.is_finite() {
            continue;
        }
        if map.is_hot(s) && hot.is_none_or(|(_, c)| cost < c) {
            hot = Some((s, cost));
        }
        let near = others.iter().filter(|&&at| flat(at, map.sectors[s].at) < SPREAD && (at[1] - map.sectors[s].at[1]).abs() < BAND).count();
        let score = cost + SPREAD_COST * near as f32;
        let line = from.map_or(0.0, |f| flat(f, map.sectors[s].at) + FLOOR_PENALTY * ((f[1] - map.sectors[s].at[1]).abs() / BAND).floor());
        priced.push((s, cost, score, line));
    }
    // The nearest by straight line are priced; the lower sector on a tie
    if from.is_some() {
        priced.sort_by(|a, b| a.3.total_cmp(&b.3).then(a.0.cmp(&b.0)));
        priced.truncate(SHORTLIST);
    }
    for (s, cost, score, _) in priced {
        if best.is_none_or(|(bs, _, b)| score < b || (score == b && s < bs)) {
            best = Some((s, cost, score));
        }
    }
    match (hot, best) {
        (Some((s, cost)), _) => Pick::Go { s, cost, reason: "hot" },
        (None, Some((s, cost, _))) => Pick::Go { s, cost, reason: "nearest" },
        (None, None) if left => Pick::NoRoute,
        (None, None) => Pick::Swept,
    }
}

impl SweepMap {
    /// par+: rainbow_ai
    /// Team `team` is `far` from where it is bound, or is bound nowhere
    pub fn set_bound(&mut self, team: u32, far: Option<f32>) {
        match far {
            Some(far) => self.bound.insert(team, far),
            None => self.bound.remove(&team),
        };
    }
}

/// par+: rainbow_ai
/// Whether team `team`, its leader at `feet` and bound for sector `t`, is to leave that room to
/// another team bound for it: one nearer to its own sector there (the lower number when level),
/// while some other room this team can get to is still to be searched
pub fn yields_room(map: &SweepMap, team: u32, t: usize, feet: V3, run: &SearchRun, now: f32) -> bool {
    if map.sectors[t].open {
        return false;
    }
    let (room, own) = (map.sectors[t].room, flat(feet, map.goal(t, None)));
    let nearer = map.claim.iter().zip(&map.sectors).any(|(held, sector)| {
        !sector.open && sector.room == room && held.is_some_and(|(other, _)| other != team && map.bound.get(&other).is_some_and(|&far| (far, other) < (own, team)))
    });
    if !nearer {
        return false;
    }
    let theirs = rooms_of_others(map, team, &(0..map.len()).collect::<Vec<_>>());
    let open_to_it = |s: usize| !theirs.contains(&s) && run.reached.get(s) == Some(&true) && free_for(map, team, s, now, &run.cooled);
    let unswept = |s: usize| !matches!(map.states[s], SectorState::Swept { .. });
    if (0..map.len()).any(unswept) {
        (0..map.len()).any(|s| unswept(s) && open_to_it(s))
    } else {
        run.revisit.as_ref().is_some_and(|(_, list)| list.iter().any(|&s| open_to_it(s)))
    }
}

/// par+: rainbow_ai
/// The sectors under a roof of the rooms that teams other than `team` are going to, for it to leave
/// while a sector of `wanted` lies in another room: none when all of `wanted` is in theirs
pub fn rooms_of_others(map: &SweepMap, team: u32, wanted: &[usize]) -> Vec<usize> {
    let theirs: Vec<u32> = map.claim.iter().zip(&map.sectors).filter(|(held, sector)| !sector.open && held.is_some_and(|(t, _)| t != team)).map(|(_, sector)| sector.room).collect();
    let out: Vec<usize> = (0..map.len()).filter(|&s| !map.sectors[s].open && theirs.contains(&map.sectors[s].room)).collect();
    if wanted.iter().all(|s| out.contains(s)) { Vec::new() } else { out }
}

/// Whether team `team` may set out to sweep sector `s` at `now`: not swept, free for it, and a way
/// leads to it
pub fn may_go(map: &SweepMap, team: u32, s: usize, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> bool {
    !matches!(map.states[s], SectorState::Swept { .. }) && free_for(map, team, s, now, cooled) && cost_at(map.sectors[s].node).is_finite()
}

/// The sector of `list` with the fewest teams at it (see `SweepMap::crowd`) and then the cheapest
/// walk, the first of them in the list
fn least_crowded(map: &SweepMap, team: u32, men: usize, own: Option<u32>, list: &[usize], cost_at: impl Fn(u32) -> f32) -> Option<usize> {
    list.iter().copied().min_by(|&a, &b| {
        map.crowd(team, men, own, a).cmp(&map.crowd(team, men, own, b)).then(cost_at(map.sectors[a].node).total_cmp(&cost_at(map.sectors[b].node)))
    })
}

/// Of several sectors in the order they are wanted, the one the ordered search takes: the first no
/// team is at, else the least crowded
pub fn choose(map: &SweepMap, team: u32, men: usize, own: Option<u32>, list: &[usize], cost_at: impl Fn(u32) -> f32) -> Option<usize> {
    list.iter().copied().find(|&s| map.crowd(team, men, own, s) == 0).or_else(|| least_crowded(map, team, men, own, list, cost_at))
}

/// Where the ordered search of a team may go next
#[derive(Clone, Debug, PartialEq)]
pub enum Ground {
    /// The house it keeps to, and the sectors left there that it may go to
    House(u32, Vec<usize>),
    /// The sectors in no house another team is in or going to
    Clear(Vec<usize>),
    /// Nothing is clear: the one sector it joins the others at
    Join(usize),
    /// Nothing it may go to
    Nothing,
}

/// The ground of team `team`, which keeps to house `own` while anything there is left that it may go
/// to; then all that is in no house of another team's, and only with nothing of that left to where the
/// fewest are, the cheapest walk first
pub fn ground(map: &SweepMap, team: u32, men: usize, own: Option<u32>, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> Ground {
    let open: Vec<usize> = (0..map.len()).filter(|&s| may_go(map, team, s, &cost_at, now, cooled)).collect();
    if let Some(house) = own {
        let inside: Vec<usize> = open.iter().copied().filter(|&s| map.house_of(s) == own).collect();
        if !inside.is_empty() {
            return Ground::House(house, inside);
        }
    }
    let clear: Vec<usize> = open.iter().copied().filter(|&s| !map.house_taken(team, men, s)).collect();
    if !clear.is_empty() {
        return Ground::Clear(clear);
    }
    least_crowded(map, team, men, None, &open, cost_at).map_or(Ground::Nothing, Ground::Join)
}

/// The sector of `within` team `team`, of `men`, takes with the ordered search, and why: the near one.
/// Each counts for its walk (`cost_at`, by
/// grid node), `SPREAD_COST` more for each other team that goes to a sector beside it, and
/// `HOT_NEARER` less where it is one of `lure` (hot, a terrorist up known in it). Of those within
/// `NEAR_TIE` of the least, a lure goes first (`hot`), then the first of the plan's order `plan`
/// (`order`), then the least (`nearest`), the lower sector on a tie
pub fn near_pick(map: &SweepMap, team: u32, men: usize, within: &[usize], plan: &[usize], lure: &[usize], cost_at: impl Fn(u32) -> f32) -> Option<(usize, &'static str)> {
    // (the other teams' targets and the plan's places are read once for the pick)
    let others: Vec<u32> = map.keeping_off(team, men).map(|p| p.team).collect();
    let taken: Vec<(u32, V3)> = map.claim.iter().zip(&map.sectors).filter_map(|(held, sector)| held.filter(|h| h.0 != team).map(|h| (h.0, sector.at))).collect();
    let mut turn = vec![usize::MAX; map.len()];
    for (i, &s) in plan.iter().enumerate() {
        turn[s] = turn[s].min(i);
    }
    let scored: Vec<(usize, f32, bool)> = within.iter().map(|&s| {
        let at = map.sectors[s].at;
        let beside = others.iter().filter(|&&t| taken.iter().any(|&(o, c)| o == t && flat(c, at) < SPREAD && (c[1] - at[1]).abs() < BAND)).count();
        let pulls = lure.contains(&s);
        let score = cost_at(map.sectors[s].node) + SPREAD_COST * beside as f32 - if pulls { HOT_NEARER } else { 0.0 };
        (s, score, pulls)
    }).collect();
    let least = scored.iter().map(|c| c.1).fold(f32::INFINITY, f32::min);
    let (s, _, pulls) = scored.into_iter().filter(|c| c.1 <= least + NEAR_TIE).min_by(|a, b| {
        (!a.2, turn[a.0]).cmp(&(!b.2, turn[b.0])).then(a.1.total_cmp(&b.1)).then(a.0.cmp(&b.0))
    })?;
    Some((s, if pulls { "hot" } else if turn[s] != usize::MAX { "order" } else { "nearest" }))
}

/// The hot sectors that pull a team: those where a terrorist still up (`up`) was last seen (`seen`,
/// as (terrorist, sector)) or is put (`known`). One whose terrorists are all
/// dealt with is a sector like any other
pub fn lures(map: &SweepMap, seen: &[(usize, usize)], up: impl Fn(usize) -> bool, known: &[usize]) -> Vec<usize> {
    let mut out: Vec<usize> = seen.iter().filter(|c| up(c.0)).map(|c| c.1).chain(known.iter().copied()).filter(|&s| map.is_hot(s)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The walk to the nearest sector team `team` may go to at `now` other than `taken`, if any: what
/// the log says beside a pick
pub fn near_free(map: &SweepMap, team: u32, taken: usize, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> Option<f32> {
    (0..map.len()).filter(|&s| s != taken && may_go(map, team, s, &cost_at, now, cooled)).map(|s| cost_at(map.sectors[s].node)).min_by(f32::total_cmp)
}

/// A rethink: the flood that weighs a hot sector while the team walks on
#[derive(Debug)]
pub struct Rethink {
    /// Where the leader stood last tick
    at: V3,
    /// How far he has walked since the flood began
    pub walked: f32,
    /// The doorway links it is priced with: the team's own when it turns
    pub bar: std::collections::HashSet<(u32, u32)>,
}

impl Rethink {
    pub fn new(at: V3, bar: std::collections::HashSet<(u32, u32)>) -> Rethink {
        Rethink { at, walked: 0.0, bar }
    }

    /// The leader stands at `feet` this tick
    pub fn walk(&mut self, feet: V3) {
        self.walked += flat(self.at, feet);
        self.at = feet;
    }

    /// The walk `cost`, priced where the flood began, as it is weighed now: the way the team goes
    /// (`present`) is that much shorter, any other may lie behind it and is that much longer
    pub fn weigh(&self, cost: f32, present: bool) -> f32 {
        if present { (cost - self.walked).max(0.0) } else { cost + self.walked }
    }
}

/// Whether a hot sector `straight` off in a straight line can turn a team with `left` to walk to
/// where it goes, `beside` costs of another team there: a walk is no shorter than the straight line
pub fn may_turn(straight: f32, left: f32, beside: usize) -> bool {
    straight - HOT_NEARER <= left + SPREAD_COST * beside as f32 + NEAR_TIE
}

/// The sector where one of the last few terrorists is known that team `team`, of `men`, goes to
/// however far: the cheapest that no other team is at, and with nothing left that is clear of them
/// (`Ground::Join`) the least crowded, before any nearer empty one
pub fn told_pick(map: &SweepMap, team: u32, men: usize, own: Option<u32>, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> Option<usize> {
    let told: Vec<usize> = map.known_sectors().into_iter().filter(|&s| may_go(map, team, s, &cost_at, now, cooled)).collect();
    if told.is_empty() {
        return None;
    }
    let clear = told.iter().copied().filter(|&s| map.crowd(team, men, own, s) == 0).min_by(|&a, &b| cost_at(map.sectors[a].node).total_cmp(&cost_at(map.sectors[b].node)));
    clear.or_else(|| {
        matches!(ground(map, team, men, own, &cost_at, now, cooled), Ground::Join(_)).then(|| least_crowded(map, team, men, own, &told, &cost_at)).flatten()
    })
}

/// Why team `team` passes over sector `s` of its order at `now`, if it does: `given_up`,
/// `unreachable` (no way leads to it now: `cost_at` infinite), `cooled` (it stalled on it a short
/// while ago) or `held` (another team is going to it); none when it may go to it
pub fn passed_over(map: &SweepMap, team: u32, s: usize, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> Option<&'static str> {
    if given_up(cooled, team, s) {
        Some("given_up")
    } else if !cost_at(map.sectors[s].node).is_finite() {
        Some("unreachable")
    } else if cooled.iter().any(|&(t, c, until)| t == team && c == s && now < until) {
        Some("cooled")
    } else if map.claim[s].is_some_and(|(t, _)| t != team) {
        Some("held")
    } else {
        None
    }
}

/// Whether sector `s` is on the floor at height `floor`: within a floor band of it
pub fn on_floor(map: &SweepMap, s: usize, floor: f32) -> bool {
    (map.sectors[s].at[1] - floor).abs() < BAND
}

/// What a team's order is of (see `next_stage`): the rooms of one floor (the sectors under a roof
/// at that height, within a floor band), or the open air at that height (the sectors open to the sky)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Rooms(f32),
    Open(f32),
}

impl Stage {
    /// Whether sector `s` is one of this stage's
    pub fn holds(self, map: &SweepMap, s: usize) -> bool {
        match self {
            Stage::Rooms(y) => !map.sectors[s].open && on_floor(map, s, y),
            Stage::Open(y) => map.sectors[s].open && on_floor(map, s, y),
        }
    }
}

impl fmt::Display for Stage {
    /// As the telemetry says it: `floor=<height> part=rooms|open`
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Stage::Rooms(y) => write!(f, "floor={y:.0} part=rooms"),
            Stage::Open(y) => write!(f, "floor={y:.0} part=open"),
        }
    }
}

/// What team `team` plans its sweep of next at `now`, of the sectors left that it may go to: on the
/// floor it stands on (its feet's height, `feet`) its rooms while one of them is left, then its open
/// air; with nothing of that floor left, the floor of the cheapest sector left (the lower sector on a
/// tie), its rooms first. None when nothing is left. The open air between rooms is passed through on
/// the way and seen as it is; what is not is swept after the floor's rooms.
pub fn next_stage(map: &SweepMap, team: u32, feet: V3, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> Option<Stage> {
    let left: Vec<(usize, f32)> = (0..map.len())
        .filter(|&s| !matches!(map.states[s], SectorState::Swept { .. }) && passed_over(map, team, s, &cost_at, now, cooled).is_none())
        .map(|s| (s, cost_at(map.sectors[s].node)))
        .collect();
    let of_floor = |y: f32| {
        let rooms = Stage::Rooms(y);
        if left.iter().any(|&(s, _)| rooms.holds(map, s)) { Some(rooms) } else { left.iter().any(|&(s, _)| Stage::Open(y).holds(map, s)).then_some(Stage::Open(y)) }
    };
    of_floor(feet[1]).or_else(|| {
        let (s, _) = left.iter().copied().min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))?;
        of_floor(map.sectors[s].at[1])
    })
}

/// Team `team`'s order of the sectors of `stage`, by the tree of sectors from where it stands
/// (`entry` and `parent`, see `sector_tree`): those not swept and not given up (with `free_only`,
/// only those it may go to at `now`), in the order of `sweep_order` (the ways other teams are going
/// along last), and those of them no way leads to
pub fn floor_plan(map: &SweepMap, team: u32, stage: Stage, entry: &[f32], parent: &[Option<usize>], now: f32, cooled: &[(u32, usize, f32)], free_only: bool) -> (Vec<usize>, Vec<usize>) {
    let wanted = |s: usize| stage.holds(map, s) && !matches!(map.states[s], SectorState::Swept { .. }) && !given_up(cooled, team, s)
        && (!free_only || free_for(map, team, s, now, cooled));
    let order = sweep_order_beside(parent, entry, wanted, |s| map.claim[s].is_some_and(|(t, _)| t != team));
    let cut = (0..map.len()).filter(|&s| wanted(s) && !entry.get(s).is_some_and(|c| c.is_finite())).collect();
    (order, cut)
}

/// Whether team `team` may pick sector `s` at `now`: it has not cooled it (see `cooled` in `pick`),
/// and no other team holds it or has lately stalled on it
fn free_for(map: &SweepMap, team: u32, s: usize, now: f32, cooled: &[(u32, usize, f32)]) -> bool {
    !cooled.iter().any(|&(t, c, until)| t == team && c == s && now < until) && !map.claim[s].is_some_and(|(t, _)| t != team) && !map.stalled[s].is_some_and(|(t, until)| t != team && now < until)
}

/// The first sector of `order` team `team` may go to at `now` (see `pick`) that a way leads to, and
/// its cost: for going where the last terrorist was known to be, or for a revisit
pub fn first_of(map: &SweepMap, order: &[usize], team: u32, cost_at: impl Fn(u32) -> f32, now: f32, cooled: &[(u32, usize, f32)]) -> Option<(usize, f32)> {
    order.iter().copied().filter(|&s| s < map.len() && free_for(map, team, s, now, cooled)).map(|s| (s, cost_at(map.sectors[s].node))).find(|(_, c)| c.is_finite())
}

/// The sectors as a tree, by the flood that priced them from where a team stands: each sector's
/// cost is that of the first of its grid places the flood reached (`cost`, by place), and the
/// sector before it is the one the flood came into that place from (`came`, by place; a place in
/// no sector (`sector_of` none) is passed back over). The sector the flood began in has none
/// before it, nor has one it never reached (its cost infinite). Each sector costs more than the one
/// before it, so the tree has no loop. As (cost, sector before), by sector.
pub fn sector_tree(cost: &[f32], came: &[(u32, Option<u32>)], sector_of: impl Fn(u32) -> Option<usize>, sectors: usize) -> (Vec<f32>, Vec<Option<usize>>) {
    let mut entry = vec![f32::INFINITY; sectors];
    let mut first = vec![u32::MAX; sectors];
    for (node, &c) in cost.iter().enumerate() {
        if let Some(s) = sector_of(node as u32).filter(|&s| s < sectors && c < entry[s]) {
            entry[s] = c;
            first[s] = node as u32;
        }
    }
    let parent = (0..sectors).map(|s| {
        let mut node = first[s];
        // Back along the flood's way into the sector's first place, to a place of another sector
        for _ in 0..came.len() {
            node = came.get(node as usize)?.0;
            if node as usize >= came.len() {
                return None;
            }
            match sector_of(node) {
                Some(p) if p != s && p < sectors => return Some(p),
                _ => {}
            }
        }
        None
    }).collect();
    (entry, parent)
}

/// The order a team sweeps the sectors `planned` says it is to sweep, by the tree of sectors from
/// where it stands (`parent` and `entry`, see `sector_tree`): room by room through the tree from
/// its root, each sector before those beyond it, and of the ways on from a sector the one whose
/// sectors to sweep reach least far first (a room off a corridor before the rest of the corridor,
/// the branch that reaches farthest last, so that the team never has to come back for what it
/// passed); on a tie the nearer, then the lower sector. A way on that holds a sector another team is
/// going to (`others`) comes after every way that does not: that way is left to that team. A sector
/// not planned is passed through for what lies beyond it; one no way leads to is never in the order.
pub fn sweep_order(parent: &[Option<usize>], entry: &[f32], planned: impl Fn(usize) -> bool) -> Vec<usize> {
    sweep_order_beside(parent, entry, planned, |_| false)
}

/// `sweep_order`, the sectors other teams are going to being `others`
pub fn sweep_order_beside(parent: &[Option<usize>], entry: &[f32], planned: impl Fn(usize) -> bool, others: impl Fn(usize) -> bool) -> Vec<usize> {
    let n = parent.len().min(entry.len());
    let reached = |s: usize| entry[s].is_finite();
    // How far each sector's branch reaches: the cost of its farthest sector to sweep (none: -inf),
    // from the farthest sectors in, each before the one before it (which costs less)
    let mut reach: Vec<f32> = (0..n).map(|s| if reached(s) && planned(s) { entry[s] } else { f32::NEG_INFINITY }).collect();
    // Whether each sector's branch holds one another team is going to
    let mut taken: Vec<bool> = (0..n).map(|s| reached(s) && others(s)).collect();
    let mut by_cost: Vec<usize> = (0..n).filter(|&s| reached(s)).collect();
    by_cost.sort_by(|&a, &b| entry[b].total_cmp(&entry[a]).then(b.cmp(&a)));
    for &s in &by_cost {
        if let Some(p) = parent[s].filter(|&p| p < n) {
            reach[p] = reach[p].max(reach[s]);
            taken[p] |= taken[s];
        }
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for s in (0..n).filter(|&s| reached(s) && reach[s].is_finite()) {
        match parent[s].filter(|&p| p < n) {
            Some(p) => children[p].push(s),
            None => roots.push(s),
        }
    }
    let rank = |a: &usize, b: &usize| taken[*a].cmp(&taken[*b]).then(reach[*a].total_cmp(&reach[*b])).then(entry[*a].total_cmp(&entry[*b])).then(a.cmp(b));
    roots.sort_by(rank);
    for c in children.iter_mut() {
        c.sort_by(rank);
    }
    // Depth first, each sector before its branches, in their order
    let mut order = Vec::new();
    let mut stack: Vec<usize> = roots.into_iter().rev().collect();
    let mut visited = vec![false; n];
    while let Some(s) = stack.pop() {
        if std::mem::replace(&mut visited[s], true) {
            continue;
        }
        if planned(s) {
            order.push(s);
        }
        stack.extend(children[s].iter().rev().copied());
    }
    order
}

/// The distance between two points along the floor
fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Whether team `team` has given sector `s` up (`cooled` holds it until `GIVEN_UP`)
pub fn given_up(cooled: &[(u32, usize, f32)], team: u32, s: usize) -> bool {
    cooled.iter().any(|&(t, c, until)| t == team && c == s && until == GIVEN_UP)
}

/// Whether any sector not swept has a way to it (`cost_at` finite) and is not given up by the
/// team, cooled for now or not: when none has, what is left is cut off from the team or given up
/// and the search is done
pub fn reachable_left(map: &SweepMap, team: u32, cost_at: impl Fn(u32) -> f32, cooled: &[(u32, usize, f32)]) -> bool {
    (0..map.len()).any(|s| !matches!(map.states[s], SectorState::Swept { .. }) && !given_up(cooled, team, s) && cost_at(map.sectors[s].node).is_finite())
}

/// How many sectors team `team` has given up that are still not swept
pub fn given_up_left(map: &SweepMap, team: u32, cooled: &[(u32, usize, f32)]) -> usize {
    (0..map.len()).filter(|&s| !matches!(map.states[s], SectorState::Swept { .. }) && given_up(cooled, team, s)).count()
}

/// The team stalled on sector `s` at `now`: it counts the stall in `stalls`, cools the sector for
/// `COOL_FOR`, and after `GIVE_UP_AFTER` stalls gives it up for good (true then)
pub fn record_stall(cooled: &mut Vec<(u32, usize, f32)>, stalls: &mut Vec<(usize, u32)>, team: u32, s: usize, now: f32) -> bool {
    let count = match stalls.iter_mut().find(|(c, _)| *c == s) {
        Some((_, n)) => {
            *n += 1;
            *n
        }
        None => {
            stalls.push((s, 1));
            1
        }
    };
    cooled.retain(|&(t, c, _)| !(t == team && c == s));
    let gave_up = count >= GIVE_UP_AFTER;
    cooled.push((team, s, if gave_up { GIVEN_UP } else { now + COOL_FOR }));
    gave_up
}

/// How many sectors not swept the team has given up, or has no way to now (`cost_at` infinite) though
/// a flood of this search reached them once (`reached`): what a door it barred cut off. A sector no
/// flood ever reached (a ledge, an island of the grid) is not one the team was kept from.
#[cfg(test)]
pub fn not_reached_left(map: &SweepMap, team: u32, cost_at: impl Fn(u32) -> f32, cooled: &[(u32, usize, f32)], reached: &[bool]) -> usize {
    (0..map.len()).filter(|&s| !matches!(map.states[s], SectorState::Swept { .. })
        && (given_up(cooled, team, s) || (reached.get(s).copied().unwrap_or(false) && !cost_at(map.sectors[s].node).is_finite()))).count()
}

/// How many sectors not swept the team has given up, or has no way to by its own ways (`cost_at`
/// infinite) though some way leads there (`anyway`: a flood by every way, ladders too, no door
/// barred): what a door it barred, a ladder, or any way the search does not take kept it from. A
/// sector no way leads to at all (a ledge, an island of the grid) is not one it was kept from.
pub fn cut_off_left(map: &SweepMap, team: u32, cost_at: impl Fn(u32) -> f32, cooled: &[(u32, usize, f32)], anyway: &[bool]) -> usize {
    (0..map.len()).filter(|&s| !matches!(map.states[s], SectorState::Swept { .. })
        && (given_up(cooled, team, s) || (anyway.get(s).copied().unwrap_or(false) && !cost_at(map.sectors[s].node).is_finite()))).count()
}

/// When the first sector cooled for team `team` (not given up) is let go, after `now`
pub fn next_retry(cooled: &[(u32, usize, f32)], team: u32, now: f32) -> Option<f32> {
    cooled.iter().filter(|&&(t, _, until)| t == team && until.is_finite() && until > now).map(|&(_, _, until)| until).reduce(f32::min)
}

/// How a team goes through a shut door on its way
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// Open it and clear the room
    Open,
    /// A flashbang through it, then clear the room
    Flash,
    /// A frag grenade through it, then clear the room
    Frag,
    /// Breach it (a charge, else a shotgun on the lock), then clear the room
    Breach,
    /// Locked, with nothing to open it: the team does not go this way
    Barred,
}

/// What the team carries that a door entry can use
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gear {
    pub flash: bool,
    pub frag: bool,
    pub charge: bool,
    pub shotgun: bool,
}

/// Which entry a team makes at a shut door, by what is known behind it and what the team carries.
/// A locked door comes first: only a breach opens it, and with nothing to breach it with the team
/// does not go that way (a grenade step would open the door whatever its lock). Of an unlocked
/// door, hostages possible mean a flashbang if one is carried, else it is opened, and never a frag;
/// contacts behind mean a flashbang, else a frag, else it is opened. A careful search never frags. With
/// hostages possible, a locked door is breached by a shotgun only, never by a charge.
pub fn entry(hostages_possible: bool, locked: bool, contacts_behind: bool, careful: bool, gear: Gear) -> Entry {
    if locked {
        // A charge's blast can hit a hostage (or a friend) behind the door: then only a shotgun on the lock
        return if (gear.charge && !hostages_possible) || gear.shotgun { Entry::Breach } else { Entry::Barred };
    }
    if hostages_possible {
        return if gear.flash { Entry::Flash } else { Entry::Open };
    }
    if contacts_behind {
        if gear.flash {
            return Entry::Flash;
        }
        if gear.frag && !careful {
            return Entry::Frag;
        }
    }
    Entry::Open
}

/// The flood that prices every sector for a pick, worked a slice a tick, and what it was started
/// with (the doors it was told were barred do not change under it)
pub struct Pending {
    pub flood: Flood,
    pub blockers: Blockers,
    /// The grid place it was started from
    pub start: u32,
}

/// A stop short of a terrorist's view
#[derive(Clone, Debug)]
pub struct Halt {
    pub since: f32,
    pub eye: super::danger::Eye,
    /// What stopped the team: a man of its own fell (`fell`), or its way runs into view (`seen`)
    pub why: &'static str,
    /// The points of the way that were in view when it stopped (none after a fall)
    pub way: Vec<V3>,
    /// The man at the edge and the place he takes, and since when he has stood on it
    pub edge: Option<(usize, V3)>,
    pub edge_since: Option<f32>,
    /// The places the others take cover at
    pub cover: Vec<(usize, V3)>,
    /// Whether a grenade has been called for
    pub thrown: bool,
}

/// A grenade being thrown: smoke to cover a crossing, or what goes at a terrorist the team stops for
#[derive(Clone, Copy, Debug)]
pub struct SmokeThrow {
    pub slot: usize,
    /// The flashbang or frag it is, none for smoke
    pub kind: Option<crate::plan::Grenade>,
    /// Where it is thrown toward
    pub at: V3,
    pub since: f32,
    /// Since when it has been wound up, when the key was last pressed, and when it left the hand
    pub wound: Option<f32>,
    pub pressed: f32,
    pub released: Option<f32>,
}

impl SmokeThrow {
    pub fn new(slot: usize, at: V3, now: f32) -> SmokeThrow {
        SmokeThrow { slot, kind: None, at, since: now, wound: None, pressed: f32::NEG_INFINITY, released: None }
    }
}

/// One team's search
pub struct SearchRun {
    /// A plan's search from a point: the go code or the hold that ends it (-1: none); none for a search ordered
    pub(super) until: Option<i32>,
    /// Since when a go code that ends it counts: from when the team set out for its point
    pub(super) set_out: f32,
    /// The wait for a team in front
    pub(super) gap: super::roads::Gap,
    /// The teams before it, and where they were going, when it last looked for its way; and when
    /// the crowded ground is next looked over
    pub(super) roads_seen: Vec<(u32, Option<usize>)>,
    pub(super) roads_next: f32,
    /// The stop for danger under way
    pub(super) halt: Option<Halt>,
    /// Since when, and from where, the team has been stopping for danger without coming on
    pub(super) stopping: Option<(f32, V3)>,
    /// Till when it goes on past the terrorists it has stopped for long enough
    pub(super) waved: f32,
    /// When the last fall it has stopped for was
    pub(super) fall_seen: f32,
    /// The terrorists it has looked for another way past, and when
    pub(super) looked: Vec<(usize, f32)>,
    /// Whether it was asked for as Search Carefully
    pub careful: bool,
    /// The team's mode and speed from before the search, given back when it ends
    pub(super) saved_mode: RoeMode,
    pub(super) saved_speed: RoeSpeed,
    /// The sector it is going to
    pub(super) target: Option<usize>,
    pub(super) progress: Progress,
    pub(super) flood: Option<Pending>,
    /// No pick is made before this time (after no way was found)
    pub(super) next_look: f32,
    pub(super) began: f32,
    /// The sectors this team stalled on, as (team, sector, until when)
    pub(super) cooled: Vec<(u32, usize, f32)>,
    /// The doorway portals it will not cross, by portal index: locked doors it found it had nothing
    /// to open, and doors that would not open for it
    pub(super) barred: Vec<bool>,
    /// The doorway portals whose doors all stand shut or locked as of this tick, by portal index: its
    /// members do not open them themselves, the entry does
    pub(super) shut: Vec<bool>,
    /// The terrorists a member has seen, with where each was last seen
    pub(super) contacts: Vec<(usize, V3)>,
    /// The door entry under way
    pub(super) entry: Option<Entering>,
    /// The doorway portals a grenade of this team's has been sent through: none goes twice
    pub(super) thrown_at: Vec<u32>,
    /// The open doorways told of as needing no flashbang, the room behind seen already
    pub(super) seen_into: Vec<u32>,
    /// When a terrorist's shot last came at one of its men, and from where
    pub(super) shot_at: Option<(f32, V3)>,
    /// The smoke throw under way, and no other before this time
    pub(super) smoke: Option<SmokeThrow>,
    pub(super) next_smoke: f32,
    /// The slots of the team's own men, the player's among them for his team, as of this tick
    pub(super) own: Vec<usize>,
    /// How many entries each doorway portal has had, as (portal, count)
    pub(super) tries: Vec<(u32, u32)>,
    /// The sectors some flood of this search has reached, by sector
    pub(super) reached: Vec<bool>,
    /// The entry in hand breaches with the shotgun only (hostages possible behind a locked door)
    pub(super) shotgun_only: bool,
    /// How many times it has stalled on each sector, as (sector, count)
    pub(super) stalls: Vec<(usize, u32)>,
    /// Since when a member has been busy without a break (see `BUSY_CAP`)
    pub(super) busy_since: Option<f32>,
    /// Since when the leader has waited without a break for a man left behind (see `BUSY_CAP`)
    pub(super) wait_since: Option<f32>,
    /// The member who led it last tick: when he falls, the next one leads on to the same sector
    pub(super) leader: Option<usize>,
    /// Until when its hold on the sector it is going to lasts (see `CLAIM_FOR`)
    pub(super) claim_until: f32,
    /// The door its leader waits at while another team goes in by its doorway
    pub(super) door_wait: Option<usize>,
    /// Whether it has said it waits for other teams to sweep what it cannot
    pub(super) waits: bool,
    /// A point it came to and could not see, and the place it looks at it from
    pub(super) vantage: Option<(V3, V3)>,
    /// The last place to look from that was not found (`search_run::unless_failed`)
    pub(super) no_vantage: Option<(V3, V3, f32)>,
    /// The flood by every way that says what a way leads to at all, under way at the end, and what
    /// it found, by sector
    pub(super) wide: Option<Pending>,
    pub(super) anyway: Option<Vec<bool>>,
    /// Why it picked the sector it is going to: `nearest`, `order` (the next of its floor's order),
    /// `hot`, `known` (where the last terrorist was last known to be), `revisit`, `hint` or `join` (with
    /// the ordered search, nothing clear of the other teams being left)
    pub(super) reason: &'static str,
    /// The revisit pass under way: since when, and the sectors still to stand in again, oldest swept first
    pub(super) revisit: Option<(f32, Vec<usize>)>,
    /// Whether the revisit pass has been made (once a search)
    pub(super) revisit_used: bool,
    /// The hostages already going with one of its members when it began (by character): only another
    /// who comes to follow one ends the search
    pub(super) escorted: Vec<usize>,
    /// Whether a terrorist has been up at some time during the search: only then does the count
    /// coming to none end it as done
    pub(super) had_up: bool,
    /// With the ordered search (`Sim::ordered_search`), the sectors of the floor it is sweeping still
    /// to go to, in their order (see `floor_plan`), and the sectors it has said it passed over, with why
    pub(super) plan: Vec<usize>,
    /// With the ordered search, the house the team keeps to
    pub(super) house: Option<u32>,
    /// With the ordered search, a sector turned hot while it walks: the flood that weighs it is run,
    /// the team going on meanwhile
    pub(super) rethink: bool,
    /// What the rethink flood under way was asked with
    pub(super) asked: Option<Rethink>,
    /// The walk to the sector it goes to, as priced when it set out
    pub(super) cost: f32,
    /// With the ordered search, the grid links of the doorways the team keeps off
    pub(super) way_bar: std::collections::HashSet<(u32, u32)>,
    pub(super) passed: Vec<(usize, &'static str)>,
    /// Whether the way over ladders is open to it: it is, once an area could not be reached by any
    /// other way while terrorists were still up (a search tries them before it says it was not reached)
    pub(super) ladders: bool,
    /// Since when the search hint (`Squad::search_hint`) is on for it: the sectors of the hint are
    /// cleared once anyone has stood in them after then
    pub(super) hint_since: Option<f32>,
}

/// A door entry under way: the door, since when, and the steps queued for it
#[derive(Clone, Debug)]
pub struct Entering {
    /// The door at it, none for an open doorway with no door
    pub door: Option<usize>,
    pub portal: u32,
    pub since: f32,
    pub steps: Vec<Step>,
    /// What it goes in with and why, as the log says it
    pub kind: &'static str,
    pub why: &'static str,
}

/// Of a team's flashbangs, this many are kept for rooms with terrorists known in them: a room nobody
/// has looked into gets one only while the team has more
pub const FLASH_KEPT: u32 = 2;

impl SearchRun {
    pub(super) fn from_plan(&self) -> bool {
        self.until.is_some()
    }

    pub(super) fn new(careful: bool, mode: RoeMode, speed: RoeSpeed, leader: V3, now: f32) -> SearchRun {
        SearchRun { until: None, set_out: now, careful, saved_mode: mode, saved_speed: speed, target: None, progress: Progress::new(leader, now), flood: None, next_look: now, began: now, cooled: Vec::new(), barred: Vec::new(), shut: Vec::new(), contacts: Vec::new(), entry: None, thrown_at: Vec::new(), seen_into: Vec::new(), shot_at: None, smoke: None, next_smoke: now, halt: None, stopping: None, waved: now, fall_seen: f32::NEG_INFINITY, looked: Vec::new(), gap: Default::default(), roads_seen: Vec::new(), roads_next: now, own: Vec::new(), tries: Vec::new(), shotgun_only: false, reached: Vec::new(), stalls: Vec::new(), busy_since: None, wait_since: None, leader: None, claim_until: now, door_wait: None, waits: false, vantage: None, no_vantage: None, wide: None, anyway: None, reason: "nearest", revisit: None, revisit_used: false, escorted: Vec::new(), had_up: false, plan: Vec::new(), house: None, rethink: false, asked: None, cost: 0.0, way_bar: Default::default(), passed: Vec::new(), ladders: false, hint_since: None }
    }
}

impl Clone for SearchRun {
    /// A copy goes without the flood under way, which starts again
    fn clone(&self) -> SearchRun {
        SearchRun { until: self.until, set_out: self.set_out, careful: self.careful, saved_mode: self.saved_mode, saved_speed: self.saved_speed, target: self.target, progress: self.progress, flood: None, next_look: if self.wide.is_some() { self.began } else { self.next_look }, began: self.began, cooled: self.cooled.clone(), barred: self.barred.clone(), shut: self.shut.clone(), contacts: self.contacts.clone(), entry: self.entry.clone(), thrown_at: self.thrown_at.clone(), seen_into: self.seen_into.clone(), shot_at: self.shot_at, smoke: self.smoke, next_smoke: self.next_smoke, halt: self.halt.clone(), stopping: self.stopping, waved: self.waved, fall_seen: self.fall_seen, looked: self.looked.clone(), gap: self.gap, roads_seen: self.roads_seen.clone(), roads_next: self.roads_next, own: self.own.clone(), tries: self.tries.clone(), shotgun_only: self.shotgun_only, reached: self.reached.clone(), stalls: self.stalls.clone(), busy_since: self.busy_since, wait_since: self.wait_since, leader: self.leader, claim_until: self.claim_until, door_wait: self.door_wait, waits: self.waits, vantage: self.vantage, no_vantage: self.no_vantage, wide: None, anyway: self.anyway.clone(), reason: self.reason, revisit: self.revisit.clone(), revisit_used: self.revisit_used, escorted: self.escorted.clone(), had_up: self.had_up, plan: self.plan.clone(), house: self.house, rethink: self.rethink, asked: None, cost: self.cost, way_bar: self.way_bar.clone(), passed: self.passed.clone(), ladders: self.ladders, hint_since: self.hint_since }
    }
}

impl fmt::Debug for SearchRun {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("SearchRun").field("careful", &self.careful).field("target", &self.target).field("began", &self.began).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::tactical::rooms::{Traces, corners, feed};
    use crate::sim::tactical::doorway::Doorway;

    fn patch(x: f32, z: f32, room: u32, node: u32) -> Patch {
        Patch { at: [x, 0.0, z], room, node }
    }

    /// Four sectors in a row, 1000 apart: nodes 0 to 3
    fn row() -> SweepMap {
        SweepMap::from_patches(&[patch(0.0, 0.0, 1, 0), patch(1000.0, 0.0, 1, 1), patch(2000.0, 0.0, 2, 2), patch(3000.0, 0.0, 2, 3)], |room| room == 2)
    }

    // ---- the ordered search's near pick

    #[test]
    fn a_pick_prices_each_sector_once() {
        let map = row();
        let asked = std::cell::Cell::new(0);
        near_pick(&map, 1, 3, &[0, 1, 2, 3], &[3, 2], &[], |n| {
            asked.set(asked.get() + 1);
            n as f32 * 100.0
        });
        assert_eq!(asked.get(), 4);
    }

    #[test]
    fn a_hot_sector_too_far_by_the_straight_line_is_not_worth_a_flood() {
        // (left to walk to the present target 1000, nothing beside it)
        assert!(may_turn(1000.0 + HOT_NEARER + NEAR_TIE, 1000.0, 0));
        assert!(!may_turn(1000.0 + HOT_NEARER + NEAR_TIE + 1.0, 1000.0, 0));
        assert!(may_turn(1000.0 + HOT_NEARER + NEAR_TIE + SPREAD_COST, 1000.0, 1));
    }

    #[test]
    fn the_walk_made_while_the_flood_ran_counts_against_a_turn() {
        let mut asked = Rethink::new([0.0; 3], Default::default());
        asked.walk([300.0, 0.0, 0.0]);
        asked.walk([300.0, 0.0, 400.0]);
        assert_eq!(asked.walked, 700.0);
        // Farther to the hot sector (it may lie behind), nearer to where the team goes (never less than nothing)
        assert_eq!(asked.weigh(1000.0, false), 1700.0);
        assert_eq!(asked.weigh(1000.0, true), 300.0);
        assert_eq!(asked.weigh(500.0, true), 0.0);
    }

    #[test]
    fn with_nothing_clear_a_room_where_one_of_the_last_two_is_known_goes_before_a_nearer_empty_one() {
        // Both rooms left are in one house, and another team is in it
        let mut map = SweepMap::from_patches(&[patch(0.0, 0.0, 1, 0), patch(2000.0, 0.0, 2, 1)], |_| false);
        map.set_houses(vec![Some(1), Some(1)]);
        map.post(2, Some(1), 3);
        let costs = |n: u32| [100.0, 900.0][n as usize];
        assert_eq!(told_pick(&map, 1, 3, None, costs, 0.0, &[]), None);
        map.known(1, [2000.0, 0.0, 0.0]);
        assert_eq!(told_pick(&map, 1, 3, None, costs, 0.0, &[]), Some(1));
    }

    #[test]
    fn a_copy_of_a_walking_search_still_weighs_what_turned_hot() {
        let mut run = SearchRun::new(false, RoeMode::Engage, RoeSpeed::Normal, [0.0; 3], 0.0);
        run.rethink = true;
        assert!(run.clone().rethink);
    }

    /// The plan's order, the hot sectors that pull and the walk costs, and what team 1 takes of `within`
    fn near(map: &SweepMap, within: &[usize], plan: &[usize], lure: &[usize], costs: &[f32]) -> Option<(usize, &'static str)> {
        near_pick(map, 1, 3, within, plan, lure, |n| costs[n as usize])
    }

    #[test]
    fn the_near_sector_goes_before_a_far_one_that_the_order_has_first() {
        assert_eq!(near(&row(), &[0, 1, 2, 3], &[0, 2, 1, 3], &[], &[3000.0, 10.0, 2000.0, 4000.0]), Some((1, "order")));
        // (one in no order is taken as the near one all the same)
        assert_eq!(near(&row(), &[0, 1], &[0], &[], &[3000.0, 10.0]), Some((1, "nearest")));
        assert_eq!(near(&row(), &[], &[], &[], &[]), None);
    }

    #[test]
    fn near_ties_go_by_the_plan_and_no_wider() {
        let costs = [1000.0, 1000.0 + NEAR_TIE, 1001.0 + NEAR_TIE, 9000.0];
        assert_eq!(near(&row(), &[0, 1, 2], &[1, 0, 2], &[], &costs), Some((1, "order")));
        assert_eq!(near(&row(), &[0, 1, 2], &[2, 0, 1], &[], &costs), Some((0, "order")));
    }

    #[test]
    fn a_sector_beside_another_teams_target_costs_the_spread_more() {
        let mut map = row();
        map.hold(2, Some(0), CLAIM_FOR);
        map.post(2, None, 3);
        // 1 is beside team 2's target, 3 is not
        assert_eq!(near(&map, &[1, 3], &[], &[], &[0.0, 100.0, 0.0, 1000.0]), Some((3, "nearest")));
        assert_eq!(near(&map, &[1, 3], &[], &[], &[0.0, 100.0, 0.0, 101.0 + SPREAD_COST + NEAR_TIE]), Some((1, "nearest")));
    }

    #[test]
    fn a_hot_sector_pulls_only_when_it_is_near() {
        let mut map = row();
        map.hot(1, 1.0);
        // A little farther than the nearest: the bonus takes it, whatever the order says
        assert_eq!(near(&map, &[0, 1], &[0, 1], &[1], &[1000.0, 1000.0 + HOT_NEARER - 1.0]), Some((1, "hot")));
        // Far off: it is left
        assert_eq!(near(&map, &[0, 1], &[0, 1], &[1], &[100.0, 3000.0]), Some((0, "order")));
    }

    #[test]
    fn only_a_hot_sector_with_a_terrorist_still_up_known_in_it_pulls() {
        let mut map = row();
        for s in [1, 2, 3] {
            map.hot(s, 1.0);
        }
        // Terrorist 7, seen in sector 1, is up; terrorist 8, seen in 2, the team has killed; 3 holds one the known places tell of
        assert_eq!(lures(&map, &[(7, 1), (8, 2), (9, 0)], |n| n != 8, &[3]), vec![1, 3]);
    }

    #[test]
    fn a_house_another_team_is_in_is_not_clear_ground_and_the_ground_beside_its_target_is() {
        // (rooms: the open ground of `row` is in no house)
        let mut map = SweepMap::from_patches(&[patch(0.0, 0.0, 1, 0), patch(1000.0, 0.0, 1, 1), patch(2000.0, 0.0, 1, 2), patch(3000.0, 0.0, 1, 3)], |_| false);
        map.set_houses(vec![None, None, Some(1), Some(1)]);
        map.hold(2, Some(0), CLAIM_FOR);
        map.post(2, None, 3);
        let costs = |_| 1.0;
        assert_eq!(ground(&map, 1, 3, None, costs, 0.0, &[]), Ground::Clear(vec![1, 2, 3]));
        map.post(2, Some(1), 3);
        assert_eq!(ground(&map, 1, 3, None, costs, 0.0, &[]), Ground::Clear(vec![1]));
        // Its own house it finishes first
        assert_eq!(ground(&map, 1, 3, Some(1), costs, 0.0, &[]), Ground::House(1, vec![2, 3]));
    }

    #[test]
    fn the_way_to_the_nearest_free_sector_not_taken_is_told() {
        let mut map = row();
        map.hold(2, Some(1), CLAIM_FOR);
        // 1 is held by team 2 and 2 is the one taken: of 0 and 3, 3 is the nearer
        assert_eq!(near_free(&map, 1, 2, |n| [50.0, 10.0, 20.0, 40.0][n as usize], 0.0, &[]), Some(40.0));
    }

    #[test]
    fn a_sector_one_team_stalled_on_is_left_by_the_others_for_a_while_and_not_by_that_team() {
        let mut map = row();
        // Sector 0 is the cheapest to every team
        let cost = |n: u32| [10.0, 20.0, 30.0, 40.0][n as usize];
        let Pick::Go { s, .. } = pick_from(&map, 2, None, cost, 0.0, &[]) else { panic!() };
        assert_eq!(s, 0);
        // Team 1 stalled on it, with no stall of its own memory kept in `cooled` for team 2
        map.stalled_on(0, 1, 60.0);
        let Pick::Go { s, .. } = pick_from(&map, 2, None, cost, 10.0, &[]) else { panic!() };
        assert_ne!(s, 0, "another team went to the sector team 1 stalled on");
        // Its own cooling is its own `cooled`: the stalling team is not kept off by the shared memory
        let Pick::Go { s, .. } = pick_from(&map, 1, None, cost, 10.0, &[]) else { panic!() };
        assert_eq!(s, 0);
        // And the others may go there again when the time is up
        let Pick::Go { s, .. } = pick_from(&map, 2, None, cost, 61.0, &[]) else { panic!() };
        assert_eq!(s, 0);
    }

    #[test]
    fn the_sectors_are_the_patches_of_the_grid() {
        let map = row();
        assert_eq!(map.len(), 4);
        assert_eq!((map.sector(2).at, map.sector(2).room, map.sector(2).node), ([2000.0, 0.0, 0.0], 2, 2));
        // Open is the room's, as the caller says
        assert_eq!((0..4).map(|s| map.sector(s).open).collect::<Vec<_>>(), [false, false, true, true]);
        assert!((0..4).all(|s| map.state(s) == SectorState::Unswept) && map.swept_count() == 0);
    }

    #[test]
    fn the_sector_numbers_are_the_nav_patch_numbers() {
        use crate::net::tactics::Navigation;
        let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let nav = Navigation::for_map(&sim, "demo", None);
        let map = SweepMap::from_patches(&nav.patches, |_| false);
        assert!(map.len() > 0 && map.len() == nav.patches.len());
        for (s, p) in nav.patches.iter().enumerate() {
            assert_eq!((map.sector(s).at, map.sector(s).room, map.sector(s).node), (p.at, p.room, p.node));
        }
        // A place in the room is in some sector
        let feet = nav.patches[0].at;
        assert!(map.sector_of(&nav, &sim, feet).is_some());
    }

    #[test]
    fn standing_within_300_of_a_one_point_sector_sweeps_it_once() {
        let mut map = row();
        assert_eq!(map.sweep_near([200.0, 0.0, 0.0], 5.0, 1), 1);
        assert_eq!(map.state(0), SectorState::Swept { at: 5.0, by: 1 });
        assert_eq!(map.swept_count(), 1);
        // Again, later and by another team: nothing changes
        assert_eq!(map.sweep_near([0.0, 0.0, 0.0], 9.0, 2), 0);
        map.walked(0, 11.0, 2);
        map.seen(0, 12.0, 2);
        assert_eq!((map.state(0), map.swept_count()), (SectorState::Swept { at: 5.0, by: 1 }, 1));
        // Past 300 nothing is swept, and a sector on another floor band is not walked
        assert_eq!(map.sweep_near([1000.0, 0.0, 400.0], 1.0, 1), 0);
        assert_eq!(map.sweep_near([1000.0, 200.0, 0.0], 1.0, 1), 0);
        assert_eq!(map.sweep_near([1000.0, 100.0, 299.0], 1.0, 1), 1);
        assert_eq!(map.swept_count(), 2);
    }

    #[test]
    fn each_sector_swept_is_told_once_with_how_from_where_and_by_whom() {
        let mut map = row();
        map.sweep_near([200.0, 0.0, 0.0], 5.0, 1);
        assert_eq!(map.take_swept(), [Swept { sector: 0, how: "walk", from: [200.0, 0.0, 0.0], by: 1 }]);
        assert!(map.take_swept().is_empty(), "told once");
        let eye = [900.0, 160.0, 0.0];
        map.look(&[(eye, yaw_of([1.0, 0.0, 0.0]))], 6.0, 2, |_, _| true);
        let told = map.take_swept();
        assert!(!told.is_empty() && told.iter().all(|t| t.how == "look" && t.from == eye && t.by == 2 && t.sector != 0), "{told:?}");
    }

    #[test]
    fn a_sector_in_view_is_seen_with_a_clear_line_in_the_cone_and_within_reach() {
        let eye = [-100.0, 160.0, 0.0];
        let yaw = yaw_of([1.0, 0.0, 0.0]);
        // Facing along the row: the sectors at 0, 1000 and 2000 (an open room, which reaches 2500) are
        // in view, the one at 3000 is 3100 away
        let mut map = row();
        assert_eq!(map.look(&[(eye, yaw)], 1.0, 1, |_, _| true), 3);
        assert_eq!((0..4).map(|s| matches!(map.state(s), SectorState::Swept { at: 1.0, by: 1 })).collect::<Vec<_>>(), [true, true, true, false]);
        // A closed room's sector is out of reach at 2000, an open one's is not
        let two = [patch(2000.0, 0.0, 1, 0), patch(-2000.0, 0.0, 2, 1)];
        let mut map = SweepMap::from_patches(&two, |room| room == 2);
        assert_eq!(map.look(&[([0.0, 160.0, 0.0], yaw)], 1.0, 1, |_, _| true), 0);
        assert_eq!(map.look(&[([0.0, 160.0, 0.0], yaw + 180.0)], 1.0, 1, |_, _| true), 1);
        assert_eq!((map.state(0), map.state(1)), (SectorState::Unswept, SectorState::Swept { at: 1.0, by: 1 }));
        // Facing away, or looking through a wall, sweeps nothing
        let mut map = row();
        assert_eq!(map.look(&[(eye, yaw + 180.0)], 1.0, 1, |_, _| true), 0);
        assert_eq!(map.look(&[(eye, yaw)], 1.0, 1, |_, _| false), 0);
        // Another viewer that sees what the first does not sweeps it
        assert_eq!(map.look(&[(eye, yaw + 180.0), ([5000.0, 160.0, 0.0], yaw + 180.0)], 1.0, 2, |_, _| true), 1, "from 5000 facing back: 3000 is 2000 off in an open room, 2000 is 3000 off, past 2500");
        assert_eq!(map.state(3), SectorState::Swept { at: 1.0, by: 2 });
    }

    #[test]
    fn the_lines_of_sight_are_shared_and_a_blocked_line_sweeps_nothing() {
        let eye = [0.0, 160.0, 0.0];
        let yaw = yaw_of([1.0, 0.0, 0.0]);
        let mut map = row();
        assert_eq!(map.look(&[(eye, yaw)], 1.0, 1, |_, _| false), 0);
        assert_eq!(map.swept_count(), 0);
        // Many sectors in view and only so many lines a tick; the round goes on where it stopped
        let wide: Vec<Patch> = (0..20).map(|k| patch(100.0 + 50.0 * k as f32, 0.0, 1, k)).collect();
        let mut map = SweepMap::from_patches(&wide, |_| false);
        let mut cast = 0;
        map.begin_tick();
        map.look(&[(eye, yaw)], 1.0, 1, |_, _| {
            cast += 1;
            false
        });
        assert_eq!(cast, RAYS_PER_TICK as usize);
        let mut again = 0;
        map.look(&[(eye, yaw)], 1.0, 1, |_, _| {
            again += 1;
            false
        });
        assert_eq!(again, 0, "the tick's lines are spent");
        map.begin_tick();
        let mut first = Vec::new();
        map.look(&[(eye, yaw)], 1.0, 1, |_, p| {
            first.push(p[0]);
            false
        });
        // The second round starts at the sector the first stopped at, not over
        assert_eq!(first[0], 100.0 + 50.0 * RAYS_PER_TICK as f32);
    }

    #[test]
    fn the_cheapest_unswept_sector_is_picked_and_ties_go_to_the_lower_index() {
        let map = row();
        let costs = [30.0, 10.0, 20.0, 10.0];
        let got = pick(&map, 1, |n| costs[n as usize], 0.0, &[]);
        assert_eq!(got, Pick::Go { s: 1, cost: 10.0, reason: "nearest" });
        let mut map = row();
        map.walked(1, 0.0, 1);
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 0.0, &[]), Pick::Go { s: 3, cost: 10.0, reason: "nearest" });
        // Every sector swept: done
        for s in 0..4 {
            map.walked(s, 1.0, 1);
        }
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 0.0, &[]), Pick::Swept);
    }

    #[test]
    fn a_sector_with_no_way_to_it_is_never_picked_and_none_reachable_is_no_route() {
        let mut map = row();
        let cost = |n: u32| if n == 2 { 50.0 } else { f32::INFINITY };
        assert_eq!(pick(&map, 1, cost, 0.0, &[]), Pick::Go { s: 2, cost: 50.0, reason: "nearest" });
        assert!(reachable_left(&map, 1, cost, &[]));
        for s in [0, 1, 2] {
            map.walked(s, 1.0, 1);
        }
        // Sector 3 is left, with no way to it: not swept, and nothing to go to
        assert_eq!(pick(&map, 1, cost, 2.0, &[]), Pick::NoRoute);
        assert!(!reachable_left(&map, 1, cost, &[]), "what is left is cut off");
        // Nothing reached at all (the start did not attach) is the same
        assert_eq!(pick(&row(), 1, |_| f32::INFINITY, 0.0, &[]), Pick::NoRoute);
    }

    #[test]
    fn progress_is_the_leader_moving_120_not_getting_nearer() {
        // The leader walks a circle 200 from the target for a long time: it moves, so no stall
        let target = [0.0, 0.0, 0.0];
        let mut p = Progress::new([200.0, 0.0, 0.0], 0.0);
        let mut moved = 0;
        for k in 1..=100 {
            let t = k as f32;
            let a = t * 0.9;
            let at = [200.0 * a.cos(), 0.0, 200.0 * a.sin()];
            moved += p.note(at, t) as u32;
            assert!(!p.stalled(t, false), "stalled at {t} s on a circle {} from the target", ((at[0] - target[0]).powi(2) + (at[2] - target[2]).powi(2)).sqrt());
        }
        assert!(moved > 20);
        // Standing still, it stalls after 8 s, not before
        let mut p = Progress::new([0.0, 0.0, 0.0], 100.0);
        assert!(!p.note([60.0, 0.0, 0.0], 103.0), "60 is not a step");
        assert!(!p.stalled(107.9, false));
        assert!(p.stalled(108.0, false));
        // A step of 120 starts the clock again
        assert!(p.note([120.0, 0.0, 0.0], 108.0));
        assert!(!p.stalled(115.9, false) && p.stalled(116.0, false));
    }

    #[test]
    fn going_back_and_forth_over_the_same_ground_is_not_headway_for_note_new() {
        // The leader swings between two places 150 apart for a long time: `note` counts every swing, `note_new` only the first
        let (a, b) = ([0.0, 0.0, 0.0], [150.0, 0.0, 0.0]);
        let (mut old, mut new) = (Progress::new(a, 0.0), Progress::new(a, 0.0));
        let (mut moved_old, mut moved_new) = (0, 0);
        for k in 1..=25 {
            let at = if k % 2 == 1 { b } else { a };
            moved_old += old.note(at, k as f32) as u32;
            moved_new += new.note_new(at, k as f32) as u32;
        }
        assert_eq!((moved_old, moved_new), (25, 1));
        assert!(!old.stalled(25.0, false) && new.stalled(25.0, false));
        // A leader that goes on to new ground keeps counting, and may come back after TRAIL_FOR
        let mut p = Progress::new(a, 0.0);
        assert!(p.note_new([200.0, 0.0, 0.0], 5.0) && p.note_new([400.0, 0.0, 0.0], 10.0));
        assert!(!p.note_new([200.0, 0.0, 0.0], 12.0), "back over ground it counted at");
        assert!(p.note_new([0.0, 0.0, 0.0], 5.0 + TRAIL_FOR + 1.0), "after the trail has gone cold");
    }

    #[test]
    fn a_leader_falling_through_the_floor_is_not_making_headway() {
        // The owner's CL16 run: the watched leader fell for good and the team waited on him 170 s
        // without a stall, since a fall is a long way moved
        for note_new in [false, true] {
            let mut p = Progress::new([0.0; 3], 0.0);
            let mut fell = false;
            for k in 1..=100 {
                let at = [0.0, -1000.0 * k as f32, 0.0];
                fell |= if note_new { p.note_new(at, k as f32 * 0.1) } else { p.note(at, k as f32 * 0.1) };
            }
            assert!(!fell, "a fall counted as headway (note_new {note_new})");
            assert!(p.stalled(10.0, false));
        }
    }

    #[test]
    fn a_busy_team_never_stalls() {
        let mut p = Progress::new([0.0; 3], 0.0);
        assert!(!p.stalled(1000.0, true));
        assert!(p.stalled(1000.0, false));
        // Holding the clock while busy starts it from the end of the busy time
        p.hold(1000.0);
        assert!(!p.stalled(1007.0, false) && p.stalled(1008.0, false));
    }

    #[test]
    fn a_cooled_sector_is_skipped_for_that_team_only() {
        let map = row();
        let costs = [10.0, 20.0, 30.0, 40.0];
        let cooled = [(1, 0, 60.0)];
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 5.0, &cooled), Pick::Go { s: 1, cost: 20.0, reason: "nearest" });
        assert_eq!(pick(&map, 2, |n| costs[n as usize], 5.0, &cooled), Pick::Go { s: 0, cost: 10.0, reason: "nearest" });
        // Cooled until 60: back after it
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 60.0, &cooled), Pick::Go { s: 0, cost: 10.0, reason: "nearest" });
        // Everything left cooled for the team, with ways to them, is no route (and a way is left)
        let all: Vec<(u32, usize, f32)> = (0..4).map(|s| (1, s, 99.0)).collect();
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 5.0, &all), Pick::NoRoute);
        assert!(reachable_left(&map, 1, |n| costs[n as usize], &all));
    }

    #[test]
    fn a_sector_is_given_up_after_two_stalls_and_never_picked_or_counted_again() {
        let map = row();
        let costs = [10.0, 20.0, 30.0, 40.0];
        let (mut cooled, mut stalls) = (Vec::new(), Vec::new());
        assert!(!record_stall(&mut cooled, &mut stalls, 1, 0, 5.0), "the first stall only cools");
        assert_eq!(cooled, [(1, 0, 65.0)]);
        // Cooled sectors come back when the cool-off ends, and not before
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 6.0, &cooled), Pick::Go { s: 1, cost: 20.0, reason: "nearest" });
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 65.0, &cooled), Pick::Go { s: 0, cost: 10.0, reason: "nearest" });
        assert!(record_stall(&mut cooled, &mut stalls, 1, 0, 70.0), "the second gives it up");
        assert_eq!(cooled, [(1, 0, GIVEN_UP)], "one entry for the sector, never two");
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 1.0e9, &cooled), Pick::Go { s: 1, cost: 20.0, reason: "nearest" }, "never, however late");
        assert_eq!(given_up_left(&map, 1, &cooled), 1);
        assert_eq!(given_up_left(&map, 2, &cooled), 0, "another team has not given it up");
        // What is left is only the given-up sector: nothing reachable is left, so the search is done
        let only_zero = |n: u32| if n == 0 { 5.0 } else { f32::INFINITY };
        assert!(!reachable_left(&map, 1, only_zero, &cooled));
        assert!(reachable_left(&map, 2, only_zero, &cooled));
    }

    #[test]
    fn a_cooled_sector_that_is_not_given_up_is_still_left_and_comes_back() {
        let map = row();
        let (mut cooled, mut stalls) = (Vec::new(), Vec::new());
        record_stall(&mut cooled, &mut stalls, 1, 2, 10.0);
        let only_two = |n: u32| if n == 2 { 5.0 } else { f32::INFINITY };
        let mut open = map.clone();
        for s in [0, 1, 3] {
            open.walked(s, 0.0, 1);
        }
        // All that is left is cooled: no pick for now, but the sector is still to be searched, and when
        assert_eq!(pick(&open, 1, only_two, 11.0, &cooled), Pick::NoRoute);
        assert!(reachable_left(&open, 1, only_two, &cooled));
        assert_eq!(next_retry(&cooled, 1, 11.0), Some(70.0));
        assert_eq!(pick(&open, 1, only_two, 70.0, &cooled), Pick::Go { s: 2, cost: 5.0, reason: "nearest" });
    }

    #[test]
    fn with_many_stalling_sectors_every_one_is_given_up_in_the_end_and_the_stalls_are_bounded() {
        // Twelve sectors, none of which can ever be reached by the walker (every try stalls):
        // the cooling of the first has ended before the last is tried, and the search still ends
        let patches: Vec<Patch> = (0..12).map(|k| patch(1000.0 * k as f32, 0.0, 1, k)).collect();
        let map = SweepMap::from_patches(&patches, |_| false);
        let (mut cooled, mut stalls) = (Vec::new(), Vec::new());
        let mut now = 0.0f32;
        let mut tries = 0;
        let cost = |n: u32| 10.0 + n as f32;
        loop {
            match pick(&map, 1, cost, now, &cooled) {
                Pick::Go { s, .. } => {
                    now += STALL_AFTER;
                    tries += 1;
                    record_stall(&mut cooled, &mut stalls, 1, s, now);
                }
                Pick::NoRoute if reachable_left(&map, 1, cost, &cooled) => now = next_retry(&cooled, 1, now).expect("a retry is due"),
                Pick::NoRoute => break,
                Pick::Swept => unreachable!("nothing was swept"),
            }
            assert!(tries <= 2 * map.len(), "stalls never exceed two for each sector");
        }
        assert_eq!(tries, 2 * map.len());
        assert_eq!(given_up_left(&map, 1, &cooled), 12);
        assert!(stalls.iter().all(|&(_, n)| n == GIVE_UP_AFTER));
    }

    #[test]
    fn the_round_of_lines_is_left_alone_when_none_are_left() {
        let patches: Vec<Patch> = (0..20).map(|k| patch(100.0 + 50.0 * k as f32, 0.0, 1, k)).collect();
        let mut map = SweepMap::from_patches(&patches, |_| false);
        let yaw = yaw_of([1.0, 0.0, 0.0]);
        let eye = [0.0, 160.0, 0.0];
        map.begin_tick();
        map.look(&[(eye, yaw)], 1.0, 1, |_, _| false);
        let at = map.cursor;
        // No lines left: the next team to look finds the cursor where the first left it
        assert_eq!(map.look(&[(eye, yaw)], 1.0, 2, |_, _| panic!("no line may be cast")), 0);
        assert_eq!(map.cursor, at);
    }

    #[test]
    fn not_reached_counts_only_what_a_flood_once_reached_and_is_now_cut_off_or_given_up() {
        // Four sectors on nodes 0 to 3; the costs of the latest flood: 0 and 1 are reached, 2 and 3 are not
        let map = row();
        let cost = |node: u32| if node < 2 { 10.0 } else { f32::INFINITY };
        // None of the cut-off ones was ever reached (a ledge, an island of the grid): not counted
        assert_eq!(not_reached_left(&map, 1, cost, &[], &[false; 4]), 0);
        // Sector 2 was reached by an earlier flood, before a door was barred: it is cut off now
        assert_eq!(not_reached_left(&map, 1, cost, &[], &[true, true, true, false]), 1);
        // A sector given up is counted, reached or not; and one swept is not
        assert_eq!(not_reached_left(&map, 1, cost, &[(1, 3, GIVEN_UP)], &[true, true, true, false]), 2);
        let mut map = row();
        map.walked(2, 5.0, 1);
        assert_eq!(not_reached_left(&map, 1, cost, &[], &[true, true, true, true]), 1);
        // Another team's give-up is not this team's
        assert_eq!(not_reached_left(&row(), 1, cost, &[(2, 3, GIVEN_UP)], &[false; 4]), 0);
    }

    #[test]
    fn the_end_of_a_search_is_called_with_the_room_clear_line() {
        assert_eq!(crate::voice::KINDS[crate::voice::K_CLEAR as usize], "clr");
    }

    // ---- the teams share the map

    /// Two teams, the same costs: the second cannot take the sector the first holds
    #[test]
    fn two_teams_never_hold_one_sector() {
        let mut map = row();
        let costs = [10.0, 20.0, 30.0, 40.0];
        let Pick::Go { s, .. } = pick(&map, 1, |n| costs[n as usize], 0.0, &[]) else { panic!() };
        map.hold(1, Some(s), CLAIM_FOR);
        assert_eq!(map.claim_of(s), Some((1, CLAIM_FOR)));
        let Pick::Go { s: other, .. } = pick(&map, 2, |n| costs[n as usize], 0.0, &[]) else { panic!() };
        assert_ne!(other, s, "team 2 took the sector team 1 holds");
        // The holder itself may keep it, and once it lets go the other may take it
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 0.0, &[]), Pick::Go { s, cost: 10.0, reason: "nearest" });
        map.hold(1, None, 0.0);
        assert_eq!(pick(&map, 2, |n| costs[n as usize], 0.0, &[]), Pick::Go { s, cost: 10.0, reason: "nearest" });
        // A team holds one sector at a time: a new hold lets the old one go
        map.hold(1, Some(0), CLAIM_FOR);
        map.hold(1, Some(2), CLAIM_FOR);
        assert_eq!((map.claim_of(0), map.claim_of(2)), (None, Some((1, CLAIM_FOR))));
        // A team whose search has ended holds nothing
        map.keep_only(&[2]);
        assert_eq!(map.claim_of(2), None);
        // With every sector held by others, there is nothing to go to now (but it is not the end)
        let mut map = row();
        for s in 0..4 {
            map.hold(10 + s as u32, Some(s), CLAIM_FOR);
        }
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 0.0, &[]), Pick::NoRoute);
        assert!(reachable_left(&map, 1, |n| costs[n as usize], &[]));
    }

    #[test]
    fn a_pick_prefers_sectors_away_from_where_the_other_teams_go() {
        // Sectors at 0, 1000, 2000, 3000: team 2 goes to 0; for team 1, 1000 (cost 10) is within
        // the spread of it, 3000 (cost 15) is not
        let map = {
            let mut m = row();
            m.hold(2, Some(0), CLAIM_FOR);
            m
        };
        let costs = [5.0, 10.0, 2000.0, 15.0];
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 0.0, &[]), Pick::Go { s: 3, cost: 15.0, reason: "nearest" });
        // Alone, the nearest is taken
        assert_eq!(pick(&row(), 1, |n| costs[n as usize], 0.0, &[]), Pick::Go { s: 0, cost: 5.0, reason: "nearest" });
    }

    #[test]
    fn the_spread_is_only_for_the_same_floor() {
        // Team 2 goes to a sector on the floor above (the same place, 400 up): the one below is not
        // near it, though it is level with it on the map
        let mut map = SweepMap::from_patches(&[Patch { at: [0.0, 400.0, 0.0], room: 1, node: 0 }, Patch { at: [0.0, 0.0, 100.0], room: 2, node: 1 }, Patch { at: [3000.0, 0.0, 0.0], room: 3, node: 2 }], |_| false);
        map.hold(2, Some(0), CLAIM_FOR);
        let costs = [1.0, 10.0, 15.0];
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 0.0, &[]), Pick::Go { s: 1, cost: 10.0, reason: "nearest" });
    }

    #[test]
    fn a_sector_a_terrorist_is_seen_in_is_neither_walked_nor_seen_and_nothing_is_counted() {
        let mut map = row();
        assert!(!map.hot(0, 1.0), "it was not swept");
        assert_eq!(map.sweep_near([0.0, 0.0, 0.0], 1.0, 1), 0, "walking past him does not sweep it");
        assert_eq!(map.state(0), SectorState::Hot { since: 1.0 });
        // A look does not spend a line on it, nor count it
        let mut cast = 0;
        assert_eq!(map.look(&[([-100.0, 160.0, 0.0], yaw_of([1.0, 0.0, 0.0]))], 1.0, 1, |_, b| {
            cast += 1;
            assert!(b[0] != 0.0, "a line to the sector he is in");
            true
        }), 2, "1000 and 2000 are seen; 0 is his");
        assert_eq!(cast, 2);
        // The next tick, unseen, it sweeps again
        map.begin_tick();
        assert_eq!(map.sweep_near([0.0, 0.0, 0.0], 2.0, 1), 1);
    }

    // A sector hot from the known places (the last few terrorists) is gone to where its terrorist
    // stands, not to its middle: coming to its middle sees nothing and stalls, again and again,
    // with him still in it. Only for the tick it is known in.
    #[test]
    fn a_sector_known_to_hold_a_terrorist_is_gone_to_where_he_is() {
        let mut map = row();
        map.begin_tick();
        let him = [400.0, 0.0, 350.0];
        map.known(1, him);
        map.hot(1, 1.0);
        assert_eq!(map.goal(1, None), him);
        map.begin_tick();
        assert_eq!(map.goal(1, None), map.sector(1).at, "not known this tick: its own point");
    }

    // ---- contacts, the revisit pass, the last terrorist

    #[test]
    fn a_terrorist_seen_makes_his_sector_hot_and_hot_is_picked_first() {
        let mut map = row();
        let costs = [10.0, 20.0, 30.0, 40.0];
        map.walked(3, 1.0, 1);
        map.begin_tick();
        assert!(!map.fresh_hot());
        // Seen in sector 3, which was swept: it is hot, and searched again before the cheaper ones
        assert!(map.hot(3, 2.0), "it had been swept");
        assert_eq!(map.state(3), SectorState::Hot { since: 2.0 });
        assert!(map.fresh_hot());
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 2.0, &[]), Pick::Go { s: 3, cost: 40.0, reason: "hot" });
        // Of two hot sectors, the cheaper
        map.hot(2, 2.0);
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 2.0, &[]), Pick::Go { s: 2, cost: 30.0, reason: "hot" });
        // Seen again the next tick: hot still, but not newly so
        map.begin_tick();
        map.hot(3, 3.0);
        assert!(!map.fresh_hot());
        assert_eq!(map.state(3), SectorState::Hot { since: 3.0 });
        // A hot sector with no way to it, cooled for the team, or held by another team is passed over
        let no_way = |n: u32| if n >= 2 { f32::INFINITY } else { costs[n as usize] };
        assert_eq!(pick(&map, 1, no_way, 3.0, &[]), Pick::Go { s: 0, cost: 10.0, reason: "nearest" });
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 3.0, &[(1, 2, 60.0), (1, 3, 60.0)]), Pick::Go { s: 0, cost: 10.0, reason: "nearest" });
        map.hold(7, Some(2), 99.0);
        assert_eq!(pick(&map, 1, |n| costs[n as usize], 3.0, &[]), Pick::Go { s: 3, cost: 40.0, reason: "hot" });
    }

    #[test]
    fn a_hot_sector_is_not_swept_by_standing_in_it() {
        let mut map = row();
        let eye = [-100.0, 160.0, 0.0];
        let yaw = yaw_of([1.0, 0.0, 0.0]);
        // He is seen in sector 0, tick after tick: standing in it, or looking at it, sweeps nothing
        for t in 1..4 {
            map.begin_tick();
            map.hot(0, t as f32);
            assert_eq!(map.sweep_near([0.0, 0.0, 0.0], t as f32, 1), 0);
            map.look(&[(eye, yaw)], t as f32, 1, |_, _| true);
            assert!(map.is_hot(0), "tick {t}");
        }
        // Out of sight now: a look from afar still does not sweep it (no line is spent on it)
        map.begin_tick();
        let mut to_zero = 0;
        map.look(&[(eye, yaw)], 5.0, 1, |_, b| {
            to_zero += (b[0] == 0.0) as u32;
            true
        });
        assert_eq!((to_zero, map.state(0)), (0, SectorState::Hot { since: 3.0 }));
        // Walked with him not in sight there: swept
        assert_eq!(map.sweep_near([0.0, 0.0, 0.0], 6.0, 2), 1);
        assert_eq!(map.state(0), SectorState::Swept { at: 6.0, by: 2 });
    }

    #[test]
    fn the_revisit_order_is_every_swept_sector_oldest_first_and_standing_in_one_again_is_marked() {
        let mut map = row();
        map.walked(2, 5.0, 1);
        map.seen(0, 3.0, 1);
        map.seen(3, 5.0, 2);
        // Those only looked at first, then the oldest swept, the lower sector on a tie; sector 1 is not swept
        assert_eq!(map.revisit_order(), [0, 3, 2]);
        assert!(map.walked_since(2, 4.0) && !map.walked_since(2, 5.0));
        assert!(!map.walked_since(0, 0.0), "seen, never stood in");
        // Standing in a swept sector again marks it, and does not count as a new sweep
        assert_eq!(map.sweep_near([0.0, 0.0, 0.0], 9.0, 1), 0);
        assert!(map.walked_since(0, 8.0));
        assert_eq!(map.state(0), SectorState::Swept { at: 3.0, by: 1 });
    }

    #[test]
    fn the_last_known_place_is_the_latest_sighting_of_one_still_up_or_gunfire_heard() {
        let mut map = row();
        assert_eq!(map.last_known(|_| true), None, "nothing seen or heard: nothing known");
        map.saw(4, [1000.0, 0.0, 0.0], 2.0);
        map.saw(5, [2000.0, 0.0, 0.0], 3.0);
        assert_eq!(map.last_known(|_| true), Some(([2000.0, 0.0, 0.0], 3.0, "seen")));
        // Only one still up counts: 5 is down
        assert_eq!(map.last_known(|i| i == 4), Some(([1000.0, 0.0, 0.0], 2.0, "seen")));
        // Seen again later, elsewhere: the newer place
        map.saw(4, [3000.0, 0.0, 0.0], 6.0);
        assert_eq!(map.last_known(|i| i == 4), Some(([3000.0, 0.0, 0.0], 6.0, "seen")));
        // Gunfire heard after that is newer
        map.heard_shot([0.0, 0.0, 0.0], 7.0);
        assert_eq!(map.last_known(|i| i == 4), Some(([0.0, 0.0, 0.0], 7.0, "heard")));
        assert_eq!(row().last_known(|_| true), None);
        // A sector swept before he was known there is to be searched again; one swept since is not
        let mut map = row();
        map.walked(0, 1.0, 1);
        map.walked(1, 9.0, 1);
        assert!(map.reopen(0, 7.0) && map.state(0) == SectorState::Unswept);
        assert!(!map.reopen(1, 7.0) && matches!(map.state(1), SectorState::Swept { .. }));
        // A place off the grid goes to the nearest sector on its floor, if one is near
        assert_eq!(map.nearest([1100.0, 50.0, 300.0]), Some(1));
        assert_eq!(map.nearest([1000.0, 400.0, 0.0]), None, "another floor");
        assert_eq!(map.nearest([1500.0, 0.0, 2000.0]), None, "too far");
    }

    #[test]
    fn a_doorway_one_team_goes_in_by_is_not_another_teams() {
        let mut map = row();
        map.enter(1, Some(7));
        assert!(map.door_taken(7, 2) && !map.door_taken(7, 1) && !map.door_taken(8, 2));
        map.enter(1, None);
        assert!(!map.door_taken(7, 2));
        map.enter(1, Some(7));
        map.keep_only(&[2]);
        assert!(!map.door_taken(7, 2), "a team whose search ended goes in by nothing");
    }

    #[test]
    fn the_search_scopes_by_their_words() {
        assert_eq!(SearchScope::from_word("ALL"), Some(SearchScope::All));
        assert_eq!(SearchScope::from_word("others"), Some(SearchScope::AllAi));
        assert_eq!(SearchScope::from_word("red"), Some(SearchScope::Team(1)));
        assert_eq!(SearchScope::from_word("gold"), Some(SearchScope::Team(3)));
        assert_eq!(SearchScope::from_word("purple"), None);
        for w in SCOPE_WORDS {
            assert_eq!(SearchScope::from_word(w).and_then(SearchScope::word), Some(w));
        }
        assert_eq!(SearchScope::Own.word(), None);
    }

    /// What a team can reach by its own ways, given to the map, keeps another team from ending
    /// while that team means to sweep it
    #[test]
    fn a_sector_one_team_cannot_reach_is_left_to_a_team_that_can() {
        let mut map = row();
        // Team 2 reaches sector 3, team 1 does not
        map.set_ways(2, vec![false, false, false, true]);
        assert_eq!(map.left_to_others(1, |s| s == 3), 1);
        assert_eq!(map.left_to_others(2, |_| false), 0, "its own ways are not another's");
        map.walked(3, 1.0, 2);
        assert_eq!(map.left_to_others(1, |s| s == 3), 0, "swept: nothing is left");
        let mut map = row();
        map.set_ways(2, vec![false, false, false, true]);
        map.keep_only(&[1]);
        assert_eq!(map.left_to_others(1, |s| s == 3), 0, "a team whose search ended takes nothing");
    }

    fn gear(flash: bool, frag: bool, charge: bool, shotgun: bool) -> Gear {
        Gear { flash, frag, charge, shotgun }
    }

    /// Every combination of what the rule looks at
    fn every_case() -> Vec<(bool, bool, bool, bool, Gear)> {
        let mut all = Vec::new();
        for bits in 0..64u32 {
            let b = |k: u32| bits & (1 << k) != 0;
            for g in 0..16u32 {
                let has = |k: u32| g & (1 << k) != 0;
                all.push((b(0), b(1), b(2), b(3), gear(has(0), has(1), has(2), has(3))));
            }
        }
        all
    }

    #[test]
    fn the_entry_rule_table() {
        let none = Gear::default();
        // Nothing special: open it and clear the room, whatever the team carries
        assert_eq!(entry(false, false, false, false, none), Entry::Open);
        assert_eq!(entry(false, false, false, false, gear(true, true, true, true)), Entry::Open);
        // Contacts behind it: a flashbang, else a frag, else just open it
        assert_eq!(entry(false, false, true, false, gear(true, true, false, false)), Entry::Flash);
        assert_eq!(entry(false, false, true, false, gear(true, false, false, false)), Entry::Flash);
        assert_eq!(entry(false, false, true, false, gear(false, true, false, false)), Entry::Frag);
        assert_eq!(entry(false, false, true, false, none), Entry::Open);
        // Searching carefully never frags, and still flashes
        assert_eq!(entry(false, false, true, true, gear(false, true, false, false)), Entry::Open);
        assert_eq!(entry(false, false, true, true, gear(true, true, false, false)), Entry::Flash);
        // Hostages possible: a flashbang if carried, else open; never a frag, contacts or not
        assert_eq!(entry(true, false, false, false, gear(true, true, false, false)), Entry::Flash);
        assert_eq!(entry(true, false, true, false, gear(false, true, false, false)), Entry::Open);
        assert_eq!(entry(true, false, false, false, none), Entry::Open);
        // Hostages beat contacts: no frag even with contacts and nothing else to throw
        assert_ne!(entry(true, false, true, false, gear(false, true, true, true)), Entry::Frag);
        // Locked: a charge or a shotgun breaches it, whatever else is true; with neither it is barred
        for hostages in [false, true] {
            for contacts in [false, true] {
                // (a charge's blast can hit a hostage behind the door: with hostages possible only a shotgun breaches)
                assert_eq!(entry(hostages, true, contacts, false, gear(true, true, true, false)), if hostages { Entry::Barred } else { Entry::Breach });
                assert_eq!(entry(hostages, true, contacts, false, gear(false, false, false, true)), Entry::Breach);
                assert_eq!(entry(hostages, true, contacts, false, gear(false, false, true, true)), Entry::Breach);
                assert_eq!(entry(hostages, true, contacts, false, gear(true, true, false, false)), Entry::Barred, "a flashbang does not unlock a door");
                assert_eq!(entry(hostages, true, contacts, true, none), Entry::Barred);
            }
        }
    }

    #[test]
    fn the_entry_rule_with_hostages_possible_never_throws_a_frag_and_careful_never_does_either() {
        let mut frags = 0;
        for (hostages, locked, contacts, careful, g) in every_case() {
            let e = entry(hostages, locked, contacts, careful, g);
            if e == Entry::Frag {
                frags += 1;
                assert!(!hostages && !careful && !locked && g.frag && !g.flash, "{hostages} {locked} {contacts} {careful} {g:?}");
            }
            // Only a locked door is breached or barred, and a locked door is never opened or thrown into
            assert_eq!(matches!(e, Entry::Breach | Entry::Barred), locked, "{hostages} {locked} {contacts} {careful} {g:?} -> {e:?}");
            assert_eq!(e == Entry::Barred, locked && !g.shotgun && !(g.charge && !hostages));
            // A grenade is thrown only when the team carries one
            assert!(e != Entry::Flash || g.flash);
            assert!(e != Entry::Frag || g.frag);
        }
        assert!(frags > 0, "the frag is chosen when it should be");
    }

    // ---- sectors as rooms, cleared when all seen, the four nearest priced

    fn at_floor(x: f32, y: f32, z: f32, room: u32, node: u32) -> Patch {
        Patch { at: [x, y, z], room, node }
    }

    /// `n` patches `gap` apart in a row, in room `room`
    fn aisle(n: usize, gap: f32, room: u32) -> Vec<Patch> {
        (0..n).map(|i| at_floor(gap * i as f32, 0.0, 0.0, room, i as u32)).collect()
    }

    #[test]
    fn a_room_grows_from_the_point_nearest_the_middle_and_a_door_splits_it() {
        // Six points in a 2 x 3 block, no wall: one room
        let block: Vec<Patch> = (0..6).map(|i| at_floor(400.0 * (i % 3) as f32, 0.0, 400.0 * (i / 3) as f32, 1, i as u32)).collect();
        assert_eq!(grow_rooms(&block, |_, _| true, |_, _| false), [vec![0, 1, 2, 3, 4, 5]]);
        // A long aisle of fourteen points (2,600 long) is more than one room, none tiny
        let long = aisle(14, 200.0, 1);
        let rooms = grow_rooms(&long, |_, _| true, |_, _| false);
        assert!(rooms.len() > 1 && rooms.len() < 14, "{rooms:?}");
        assert_eq!(rooms.iter().map(Vec::len).sum::<usize>(), 14);
        assert!(rooms.iter().all(|r| r.len() > TINY_ROOM), "tiny ones are merged: {rooms:?}");
        // Two rooms with a door between them stay two, even at two points each, and a line joins them
        let mut two = aisle(4, 400.0, 1);
        two[2].room = 2;
        two[3].room = 2;
        assert_eq!(grow_rooms(&two, |_, _| true, |a, b| a != b), [vec![0, 1], vec![2, 3]]);
        // The same with no door: one
        assert_eq!(grow_rooms(&two, |_, _| true, |_, _| false), [vec![0, 1, 2, 3]]);
        // A wall (no line) splits it as well, and the one point left joins no one
        let mut lone = aisle(3, 400.0, 1);
        lone.push(at_floor(1200.0, 0.0, 0.0, 1, 3));
        let wall = |a: V3, b: V3| (a[0] < 1000.0) == (b[0] < 1000.0);
        assert_eq!(grow_rooms(&lone, wall, |_, _| false), [vec![0, 1, 2], vec![3]]);
    }

    #[test]
    fn a_tiny_room_joins_the_nearest_room_next_to_it_and_floors_do_not_join() {
        // A point 900 off a room of four, no door: it joins
        let mut near = aisle(4, 400.0, 1);
        near.push(at_floor(1200.0 + 900.0, 0.0, 0.0, 2, 4));
        assert_eq!(grow_rooms(&near, |_, _| true, |_, _| false), [vec![0, 1, 2, 3, 4]]);
        // The same across a door: it stays
        assert_eq!(grow_rooms(&near, |_, _| true, |a, b| a != b), [vec![0, 1, 2, 3], vec![4]]);
        // A floor above is another room, however near its points
        let mut stacked = aisle(3, 400.0, 1);
        stacked.extend(aisle(3, 400.0, 1).into_iter().map(|p| at_floor(p.at[0], 400.0, 0.0, 1, p.node + 3)));
        assert_eq!(grow_rooms(&stacked, |_, _| true, |_, _| false), [vec![0, 1, 2], vec![3, 4, 5]]);
    }

    /// Seven points 200 apart in one sector, and a viewer at the doorway who sees the first `n` of them
    fn seen_by_one(n: usize) -> SweepMap {
        let patches = aisle(7, 200.0, 1);
        let mut map = SweepMap::from_groups(&patches, &[(0..7).collect()], |_| false);
        map.begin_tick();
        let viewers = [([-100.0, 160.0, 0.0], yaw_of([1.0, 0.0, 0.0]))];
        map.look(&viewers, 1.0, 1, |_, to| to[0] < 200.0 * n as f32 - 1.0);
        map
    }

    #[test]
    fn a_room_seen_whole_is_walked_again_on_a_revisit_only_with_walk_again() {
        // Every point of the room seen from its doorway, none stood at
        let mut old = seen_by_one(7);
        assert_eq!(old.state(0), SectorState::Swept { at: 1.0, by: 1 });
        // As before: seen points count as stood in, so the revisit is over before it begins and its
        // goal is the room's own point, wherever the team stands
        assert!(old.walked_since(0, 2.0), "the revisit of a room seen whole was done at once");
        assert_eq!(old.goal(0, Some(2.0)), old.sector(0).at);
        // With walk_again the team stands at each point again, seen or not, before it is done
        let mut map = seen_by_one(7);
        map.set_walk_again(true);
        assert!(!map.walked_since(0, 2.0));
        assert_eq!(map.goal(0, Some(2.0)), [0.0, 0.0, 0.0], "the first point not stood at");
        for x in [0.0, 400.0, 800.0] {
            map.sweep_near([x, 0.0, 0.0], 3.0, 1);
        }
        assert!(!map.walked_since(0, 2.0), "the far end is not stood at yet");
        assert_eq!(map.goal(0, Some(2.0)), [1200.0, 0.0, 0.0], "on to the first point beyond 300");
        map.sweep_near([1200.0, 0.0, 0.0], 4.0, 1);
        assert!(map.walked_since(0, 2.0));
        // (the old map, stood at nowhere, has not changed its mind)
        old.sweep_near([0.0, 0.0, 0.0], 3.0, 1);
        assert!(old.walked_since(0, 2.0));
    }

    #[test]
    fn a_point_walked_past_behind_a_wall_is_not_stood_at() {
        let mut map = seen_by_one(7);
        map.set_walk_again(true);
        // 200 from the first point, inside the 300 that is standing at it, a wall between
        let feet = [-200.0, 0.0, 0.0];
        map.sweep_near_seen(feet, feet, 3.0, 1, |_, _| false);
        assert_eq!(map.goal(0, Some(2.0)), [0.0, 0.0, 0.0], "not stood at: he cannot see it");
        // With his eye on it, it is; and so it is when he stands on it, whatever hides it
        map.sweep_near_seen(feet, feet, 3.0, 1, |_, _| true);
        assert_ne!(map.goal(0, Some(2.0)), [0.0, 0.0, 0.0]);
        let mut map = seen_by_one(7);
        map.set_walk_again(true);
        map.sweep_near_seen([30.0, 0.0, 0.0], feet, 3.0, 1, |_, _| false);
        assert_ne!(map.goal(0, Some(2.0)), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_sector_is_swept_only_when_all_of_its_points_are_seen() {
        assert_eq!(seen_by_one(6).state(0), SectorState::Unswept, "6 of 7 is not all");
        assert_eq!(seen_by_one(7).state(0), SectorState::Swept { at: 1.0, by: 1 });
        // Points walked past (within 150) are seen as well; coming to the sector's own point, or near it, sweeps nothing
        let patches = aisle(7, 400.0, 1);
        let mut map = SweepMap::from_groups(&patches, &[(0..7).collect()], |_| false);
        for (k, x) in [0.0, 400.0, 800.0, 1200.0, 1600.0, 2000.0].into_iter().enumerate() {
            map.sweep_near([x, 0.0, 0.0], 2.0, 1);
            assert_eq!(map.state(0), SectorState::Unswept, "{} of 7", k + 1);
        }
        // The goal is the unseen point nearest the sector's own, until none is left
        assert_eq!(map.goal(0, None), [2400.0, 0.0, 0.0]);
        map.sweep_near([2400.0, 0.0, 100.0], 3.0, 1);
        assert_eq!(map.state(0), SectorState::Swept { at: 3.0, by: 1 });
        assert_eq!(map.weight(0), 7);
    }

    /// A room of one row of `n` points, 200 apart, with a corner at `corner`, stood for at `stand`
    fn cornered(n: usize, corner: V3, stand: V3) -> SweepMap {
        let patches = aisle(n, 200.0, 1);
        let mut map = SweepMap::from_groups(&patches, &[(0..n).collect()], |_| false);
        map.set_corners(&patches, &[(corner, 1, stand)], |_, _, _| Some(stand));
        map.begin_tick();
        map
    }

    fn east() -> [(V3, f32); 1] {
        [([-100.0, 160.0, 0.0], yaw_of([1.0, 0.0, 0.0]))]
    }

    fn edge_of(room: u32, minus: f32, plus: f32) -> DoorEdge {
        let frame = Doorway { centre: [0.0; 3], along: [1.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0], width: 100.0 };
        let traces = Traces { minus, plus, deep: 500.0 };
        DoorEdge { portal: Some(0), doors: Vec::new(), room, frame, hinge: None, swings_toward: false, traces, feed: feed(&traces), corners: corners(&frame, &traces, 30.0) }
    }

    #[test]
    fn a_rooms_corners_are_those_under_a_roof_with_room_for_a_body_beside_the_door() {
        let edges = [edge_of(1, 300.0, 400.0), edge_of(2, 300.0, 400.0), edge_of(1, 20.0, 400.0)];
        let got = room_corners(&edges, 30.0, &[2]);
        // (room 2 is open to the sky; the third edge's minus side has no room for a body: that corner is in the wall)
        assert_eq!(got, [(edges[0].corners[0], 1, [0.0; 3]), (edges[0].corners[1], 1, [0.0; 3]), (edges[2].corners[1], 1, [0.0; 3])]);
    }

    #[test]
    fn a_corner_belongs_to_the_sector_of_its_room_and_floor_and_one_nothing_sees_is_left_out() {
        let patches = [patch(0.0, 0.0, 1, 0), patch(1000.0, 0.0, 1, 1), patch(300.0, 0.0, 2, 2), at_floor(300.0, 1000.0, 0.0, 1, 3)];
        let mut map = SweepMap::from_patches(&patches, |_| false);
        // Nearest point of all is in room 2 and then on the floor above: the corner is sector 0's
        let near = [([300.0, 0.0, 0.0], 1), ([900.0, 0.0, 0.0], 1), ([0.0, 3000.0, 0.0], 1), ([0.0, 0.0, 0.0], 9), ([500.0, 0.0, 500.0], 1)].map(|(c, room)| (c, room, c));
        map.set_corners(&patches, &near, |c, _, _| (c[2] == 0.0).then_some(c));
        assert_eq!((0..4).map(|s| map.corners_of(s)).collect::<Vec<_>>(), [1, 1, 0, 0]);
    }

    #[test]
    fn a_sector_with_all_points_seen_is_not_swept_until_its_corner_is_looked_into() {
        let mut map = cornered(3, [100.0, 0.0, 500.0], [200.0, 0.0, 400.0]);
        // Every point seen from the doorway, the corner hidden
        assert_eq!(map.look(&east(), 1.0, 1, |_, to| to[2] < 100.0), 0);
        assert_eq!((map.state(0), map.corners_left(0), map.only_corners_left(0)), (SectorState::Unswept, 1, true));
        // The man goes to where the corner can be seen, and that place counts as unseen
        assert_eq!(map.goal_from(0, None, [0.0; 3]), [200.0, 0.0, 400.0]);
        assert!(map.is_unseen_point(0, [200.0, 0.0, 400.0]));
        // Walking near it with a wall between sees nothing; with his eye on it, the sector is swept
        let feet = [100.0, 0.0, 400.0];
        assert_eq!(map.sweep_near_seen(feet, feet, 2.0, 1, |_, _| false), 0);
        assert_eq!(map.sweep_near_seen(feet, feet, 3.0, 2, |_, _| true), 1);
        assert_eq!((map.state(0), map.corners_left(0), map.corners_of(0)), (SectorState::Swept { at: 3.0, by: 2 }, 0, 1));
    }

    #[test]
    fn a_corner_is_seen_by_looking_round_and_shares_the_ticks_lines() {
        let mut map = cornered(RAYS_PER_TICK as usize, [500.0, 0.0, 100.0], [500.0, 0.0, 0.0]);
        let mut cast = 0;
        let near = [([-10.0, 160.0, 0.0], yaw_of([1.0, 0.0, 0.0]))];
        map.look(&near, 1.0, 1, |_, _| {
            cast += 1;
            true
        });
        // The points take all the tick's lines: the corner waits for the next tick
        assert_eq!((cast, map.corners_left(0), map.state(0)), (RAYS_PER_TICK, 1, SectorState::Unswept));
        map.begin_tick();
        assert_eq!(map.look(&near, 2.0, 1, |_, _| true), 1);
        assert_eq!(map.state(0), SectorState::Swept { at: 2.0, by: 1 });
    }

    #[test]
    fn a_room_of_one_point_and_a_hot_one_need_their_corners_too() {
        let mut map = cornered(1, [0.0, 0.0, 500.0], [0.0, 0.0, 400.0]);
        map.sweep_near([0.0; 3], 1.0, 1);
        assert_eq!(map.state(0), SectorState::Unswept);
        map.hot(0, 2.0);
        map.begin_tick();
        map.sweep_near([0.0; 3], 3.0, 1);
        assert!(map.is_hot(0));
        assert_eq!(map.goal_from(0, None, [0.0; 3]), [0.0, 0.0, 400.0]);
        map.sweep_near([0.0, 0.0, 400.0], 3.5, 1);
        assert!(map.is_hot(0) && map.corners_left(0) == 0);
        assert_eq!(map.goal_from(0, None, [0.0; 3]), [0.0; 3]);
        map.sweep_near([0.0; 3], 4.0, 1);
        assert_eq!(map.state(0), SectorState::Swept { at: 4.0, by: 1 });
        // Searched again, the corner is to be looked into again
        assert!(map.reopen(0, 5.0));
        assert_eq!(map.corners_left(0), 1);
    }

    #[test]
    fn a_corner_still_unseen_gets_one_try_of_a_bounded_time_and_then_counts_as_looked_into() {
        let mut map = cornered(1, [0.0, 0.0, 500.0], [0.0, 0.0, 400.0]);
        map.sweep_near([0.0; 3], 1.0, 1);
        let stand = [0.0, 0.0, 400.0];
        assert_eq!(map.corner_at(0, stand), Some([0.0, 0.0, 500.0]));
        assert!(!map.try_corner(0, stand, 10.0, 1));
        assert!(!map.try_corner(0, stand, 10.0 + LISTEN_FOR - 0.1, 1));
        assert_eq!(map.corners_left(0), 1);
        assert!(map.try_corner(0, stand, 10.0 + LISTEN_FOR, 1));
        assert_eq!((map.corners_left(0), map.state(0)), (0, SectorState::Swept { at: 10.0 + LISTEN_FOR, by: 1 }));
        assert_eq!(map.take_given(), [GivenUp { sector: 0, at: [0.0, 0.0, 500.0], by: 1, why: "unseen" }]);
    }

    #[test]
    fn corners_a_team_cannot_get_to_are_given_up_and_the_sector_is_swept() {
        let mut map = cornered(1, [0.0, 0.0, 500.0], [0.0, 0.0, 400.0]);
        map.sweep_near([0.0; 3], 1.0, 1);
        map.give_up_corners(0, 2.0, 3, "stall");
        assert_eq!(map.state(0), SectorState::Swept { at: 2.0, by: 3 });
        assert_eq!(map.take_given().iter().map(|g| g.why).collect::<Vec<_>>(), ["stall"]);
    }

    #[test]
    fn a_sector_marked_walked_by_order_counts_its_corners_as_looked_into() {
        let mut map = cornered(3, [0.0, 0.0, 500.0], [0.0, 0.0, 400.0]);
        map.walked(0, 1.0, 9);
        assert_eq!((map.corners_left(0), map.state(0)), (0, SectorState::Swept { at: 1.0, by: 9 }));
    }

    #[test]
    fn the_four_nearest_by_straight_line_are_priced_and_the_cheapest_of_those_goes() {
        // Six sectors in a row, 1,000 apart, the team at the first; the last has a cheap way though far
        let map = SweepMap::from_patches(&aisle(6, 1000.0, 1), |_| false);
        let costs = [900.0, 800.0, 700.0, 600.0, 500.0, 10.0];
        let Pick::Go { s, .. } = pick_from(&map, 1, Some([0.0, 0.0, 0.0]), |n| costs[n as usize], 0.0, &[]) else { panic!() };
        assert_eq!(s, 3, "the four nearest are 0 to 3: the cheapest of them");
        let Pick::Go { s, .. } = pick(&map, 1, |n| costs[n as usize], 0.0, &[]) else { panic!() };
        assert_eq!(s, 5, "with no place, all are priced");
        // A floor between adds to the line
        let upper = [at_floor(0.0, 0.0, 0.0, 1, 0), at_floor(100.0, 400.0, 0.0, 1, 1), at_floor(1000.0, 0.0, 0.0, 1, 2), at_floor(2000.0, 0.0, 0.0, 1, 3), at_floor(3000.0, 0.0, 0.0, 1, 4), at_floor(4000.0, 0.0, 0.0, 1, 5)];
        let map = SweepMap::from_patches(&upper, |_| false);
        let costs = [900.0, 5.0, 800.0, 700.0, 600.0, 500.0];
        let Pick::Go { s, .. } = pick_from(&map, 1, Some([50.0, 400.0, 0.0]), |n| costs[n as usize], 0.0, &[]) else { panic!() };
        assert_eq!(s, 1, "its own floor first, and cheapest");
        let Pick::Go { s, .. } = pick_from(&map, 1, Some([0.0, 0.0, 0.0]), |n| costs[n as usize], 0.0, &[]) else { panic!() };
        assert_eq!(s, 4, "0, 2, 3 and 4 are the nearest by line (1 is a floor up), and 4 is the cheapest of them");
    }

    /// A corridor of three sectors (0 to 2) with a room off each (3 to 5), the team in the first:
    /// each room's door farther than the next stretch of corridor
    fn corridor() -> (Vec<Option<usize>>, Vec<f32>) {
        let parent = vec![None, Some(0), Some(1), Some(0), Some(1), Some(2)];
        let entry = vec![0.0, 300.0, 600.0, 700.0, 1000.0, 1300.0];
        (parent, entry)
    }

    #[test]
    fn the_sweep_takes_the_room_off_each_stretch_before_going_on_down_the_corridor() {
        let (parent, entry) = corridor();
        // The cheapest first would go 1, 2, 3 (back), 4, 5: the room at the start is left behind
        let order = sweep_order(&parent, &entry, |s| s != 0);
        assert_eq!(order, [3, 1, 4, 2, 5]);
        // What is swept already is passed through, not gone to, and what lies beyond it still comes in turn
        assert_eq!(sweep_order(&parent, &entry, |s| ![0, 1].contains(&s)), [3, 4, 2, 5]);
    }

    #[test]
    fn the_branch_reaching_farthest_goes_last_and_a_tie_goes_to_the_lower_sector() {
        // Two wings from the start: the left one short (1, 2), the right one long (3, 4)
        let parent = vec![None, Some(0), Some(1), Some(0), Some(3)];
        let entry = vec![0.0, 500.0, 900.0, 400.0, 2000.0];
        assert_eq!(sweep_order(&parent, &entry, |s| s != 0), [1, 2, 3, 4], "the nearer right wing goes last: it reaches farther");
        // Two rooms off the start as far as each other: the lower sector first
        let parent = vec![None, Some(0), Some(0)];
        let entry = vec![0.0, 500.0, 500.0];
        assert_eq!(sweep_order(&parent, &entry, |s| s != 0), [1, 2]);
    }

    #[test]
    fn a_way_another_team_is_going_along_comes_last() {
        let (parent, entry) = corridor();
        // Another team is going to the room off the first stretch: the corridor first, that room last
        assert_eq!(sweep_order_beside(&parent, &entry, |s| s != 0, |s| s == 3), [1, 4, 2, 5, 3]);
        // ... or down the corridor (sector 2): the room at the start, the room off the second stretch, then on
        assert_eq!(sweep_order_beside(&parent, &entry, |s| s != 0, |s| s == 2), [3, 1, 4, 2, 5]);
    }

    #[test]
    fn a_sector_not_to_be_swept_is_passed_through_and_one_no_way_leads_to_is_never_in_the_order() {
        // 0 the start, 1 a stair up (not on the floor), 2 a room reached only by it, 3 cut off
        let parent = vec![None, Some(0), Some(1), None];
        let entry = vec![0.0, 400.0, 800.0, f32::INFINITY];
        assert_eq!(sweep_order(&parent, &entry, |s| s == 2 || s == 3), [2]);
    }

    #[test]
    fn the_tree_of_sectors_is_the_floods_first_way_into_each() {
        // Six grid places: 0 and 1 in sector 0, 2 in none (between), 3 and 4 in sector 1, 5 in sector 2
        let sector = [Some(0), Some(0), None, Some(1), Some(1), Some(2)];
        let cost = [0.0, 100.0, 200.0, 300.0, 250.0, f32::INFINITY];
        // 4 is reached from 2 (cheaper than 3, which came from 4), 2 from 1
        let came = [(u32::MAX, None), (0, None), (1, Some(7)), (4, None), (2, Some(7)), (u32::MAX, None)];
        let (entry, parent) = sector_tree(&cost, &came, |n| sector[n as usize], 3);
        assert_eq!(entry, [0.0, 250.0, f32::INFINITY]);
        assert_eq!(parent, [None, Some(0), None], "sector 1's first place came from one in no sector, which came from sector 0");
    }

    /// Two floors: sectors 0 to 2 on the ground (0 the start), 3 and 4 a floor up (400), and 5 in the
    /// open air beside them; nodes as sectors
    fn two_floors() -> SweepMap {
        SweepMap::from_patches(&[at_floor(0.0, 0.0, 0.0, 1, 0), at_floor(1000.0, 0.0, 0.0, 1, 1), at_floor(2000.0, 0.0, 0.0, 2, 2), at_floor(0.0, 400.0, 500.0, 3, 3), at_floor(1000.0, 400.0, 500.0, 3, 4), at_floor(-500.0, 0.0, 0.0, 9, 5)], |room| room == 9)
    }

    #[test]
    fn a_floor_is_planned_rooms_first_then_its_open_air_and_the_teams_own_floor_before_the_nearest_others() {
        let mut map = two_floors();
        let costs = [0.0, 3000.0, 4000.0, 600.0, 900.0, 100.0];
        let cost = |n: u32| costs[n as usize];
        // The floor up and the open air are cheaper, but the ground has rooms left
        assert_eq!(next_stage(&map, 1, [0.0, 10.0, 0.0], cost, 0.0, &[]), Some(Stage::Rooms(10.0)));
        for s in 0..3 {
            map.walked(s, 1.0, 1);
        }
        assert_eq!(next_stage(&map, 1, [0.0, 10.0, 0.0], cost, 2.0, &[]), Some(Stage::Open(10.0)), "then the ground's open air");
        map.walked(5, 1.0, 1);
        assert_eq!(next_stage(&map, 1, [0.0, 10.0, 0.0], cost, 2.0, &[]), Some(Stage::Rooms(400.0)));
        for s in 3..5 {
            map.walked(s, 1.0, 1);
        }
        assert_eq!(next_stage(&map, 1, [0.0, 10.0, 0.0], cost, 2.0, &[]), None);
        // What another team holds or this one gave up is not left for it; nor is open air it went past
        let mut map = two_floors();
        map.walked(0, 1.0, 1);
        map.walked(5, 1.0, 1);
        map.hold(2, Some(1), 99.0);
        let cooled = [(1, 2, GIVEN_UP)];
        assert_eq!(next_stage(&map, 1, [0.0, 0.0, 0.0], cost, 2.0, &cooled), Some(Stage::Rooms(400.0)));
        assert_eq!((Stage::Rooms(400.0).to_string(), Stage::Open(-3.0).to_string()), ("floor=400 part=rooms".to_string(), "floor=-3 part=open".to_string()));
    }

    #[test]
    fn a_floors_plan_holds_its_sectors_left_in_order_and_says_which_no_way_leads_to() {
        let mut map = two_floors();
        map.walked(0, 1.0, 1);
        // 2 is beyond 1; 3 and 4 are up a floor; 1 is cut off from the start this time; 5 is outside
        let parent = vec![None, None, Some(0), Some(0), Some(3), Some(0)];
        let entry = vec![0.0, f32::INFINITY, 4000.0, 600.0, 900.0, 100.0];
        let (order, cut) = floor_plan(&map, 1, Stage::Rooms(0.0), &entry, &parent, 2.0, &[], false);
        assert_eq!((order, cut), (vec![2], vec![1]), "the open air beside the ground's rooms is not one of them");
        let (order, cut) = floor_plan(&map, 1, Stage::Rooms(400.0), &entry, &parent, 2.0, &[], false);
        assert_eq!((order, cut), (vec![3, 4], vec![]));
        assert_eq!(floor_plan(&map, 1, Stage::Open(0.0), &entry, &parent, 2.0, &[], false), (vec![5], vec![]));
        // Held by another team: in the plan, but not when only those it may go to are asked for
        map.hold(2, Some(3), 99.0);
        assert_eq!(floor_plan(&map, 1, Stage::Rooms(400.0), &entry, &parent, 2.0, &[], false).0, [3, 4]);
        assert_eq!(floor_plan(&map, 1, Stage::Rooms(400.0), &entry, &parent, 2.0, &[], true).0, [4]);
        assert_eq!(passed_over(&map, 1, 3, |_| 1.0, 2.0, &[]), Some("held"));
        assert_eq!(passed_over(&map, 1, 4, |_| f32::INFINITY, 2.0, &[]), Some("unreachable"));
        assert_eq!(passed_over(&map, 1, 4, |_| 1.0, 2.0, &[(1, 4, 60.0)]), Some("cooled"));
        assert_eq!(passed_over(&map, 1, 4, |_| 1.0, 2.0, &[(1, 4, GIVEN_UP)]), Some("given_up"));
        assert_eq!(passed_over(&map, 1, 4, |_| 1.0, 2.0, &[]), None);
    }

    // A dev line for a sector: its state, and which teams can still reach it; a team that cannot
    // (given up or no way) is named as such
    #[test]
    fn a_sector_is_described_with_who_can_reach_it() {
        let mut map = row();
        let line = map.describe_sector(1);
        assert!(line.starts_with("sector 1 (room 1): unswept"), "{line}");
        map.stalled_on(1, 2, 50.0);
        map.set_ways(1, vec![true, false, true, true]);
        map.set_ways(3, vec![true, true, true, true]);
        let line = map.describe_sector(1);
        assert!(line.contains("stalled by team 2 until 50"), "{line}");
        assert!(line.contains("reached by teams [3], not by [1]"), "{line}");
        assert_eq!(map.describe_sector(9), "no sector 9");
    }

    // ---- houses and spread (the ordered search)

    /// Two houses of two rooms each (sectors 0 1 and 2 3) and two places of open ground (4 and 5), all
    /// far from one another but where `at` says otherwise
    fn village(at: [f32; 6]) -> SweepMap {
        let patches: Vec<Patch> = (0..6).map(|i| patch(at[i], 0.0, if i < 4 { 1 } else { 2 }, i as u32)).collect();
        let mut map = SweepMap::from_patches(&patches, |room| room == 2);
        map.set_houses(vec![Some(0), Some(0), Some(1), Some(1), None, None]);
        map
    }

    const APART: [f32; 6] = [0.0, 3000.0, 6000.0, 9000.0, 12000.0, 15000.0];

    fn walk(n: u32) -> f32 {
        (n + 1) as f32 * 10.0
    }

    /// Team `team`, of `men`, is going to sector `s` of house `house`
    fn going(map: &mut SweepMap, team: u32, men: usize, s: usize) {
        map.hold(team, Some(s), 100.0);
        let house = map.house_of(s);
        map.post(team, house, men);
    }

    // The first revisit pass keeps off the room another team is going to, as a first pick does
    #[test]
    fn the_first_revisit_pass_leaves_another_teams_room() {
        let pick = |splitsearch: bool| {
            let (mut sim, _) = crate::sim::squad::tests::room(1);
            sim.ordered_search = true;
            let mut squad = crate::sim::squad::Squad::new(None);
            squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
            squad.set_switches(crate::sim::squad::Switches { splitsearch, ..Default::default() });
            squad.team.number = 2;
            let mut map = village(APART);
            going(&mut map, 1, 3, 0);
            // Swept before: one more of that room, longest ago, and open ground
            map.states[2] = SectorState::Swept { at: 1.0, by: 2 };
            map.states[4] = SectorState::Swept { at: 5.0, by: 2 };
            let mut run = SearchRun::new(false, RoeMode::Engage, RoeSpeed::Normal, [0.0; 3], 10.0);
            squad.next_revisit(&sim, &mut run, &map, |_| 1.0, 3, 10.0, true).map(|p| p.0)
        };
        assert_eq!(pick(false), Some(2), "the scene does not test the part");
        assert_eq!(pick(true), Some(4));
    }

    // Sectors 0 to 3 are one room, 4 and 5 open ground
    #[test]
    fn a_room_another_team_goes_to_is_left_while_another_room_is_wanted() {
        let mut map = village(APART);
        going(&mut map, 1, 6, 0);
        assert_eq!(rooms_of_others(&map, 2, &[1, 4]), [0, 1, 2, 3]);
        // Nothing else wanted: the room is not kept from it
        assert_eq!(rooms_of_others(&map, 2, &[1, 2]), Vec::<usize>::new());
        // A team's own room is its own
        assert_eq!(rooms_of_others(&map, 1, &[1, 4]), Vec::<usize>::new());
        // Open ground is no room
        going(&mut map, 1, 6, 4);
        assert_eq!(rooms_of_others(&map, 2, &[1, 5]), Vec::<usize>::new());
    }

    #[test]
    fn an_open_sector_is_in_no_house() {
        let map = village(APART);
        assert_eq!((0..6).map(|s| map.house_of(s)).collect::<Vec<_>>(), [Some(0), Some(0), Some(1), Some(1), None, None]);
    }

    #[test]
    fn another_teams_house_is_not_chosen_while_anything_else_is_left() {
        let mut map = village(APART);
        going(&mut map, 1, 6, 0);
        assert_eq!(ground(&map, 2, 6, None, walk, 0.0, &[]), Ground::Clear(vec![2, 3, 4, 5]));
        // Its own kept house is not one another team has
        assert_eq!(map.crowd(2, 6, None, 1), 1);
        assert_eq!(map.crowd(2, 6, Some(0), 1), 0);
    }

    #[test]
    fn a_sector_near_another_teams_target_stays_on_the_ground_and_costs_more() {
        // Open place 4 stands 500 from team 1's room
        let mut map = village([0.0, 3000.0, 6000.0, 9000.0, 500.0, 15000.0]);
        going(&mut map, 1, 6, 0);
        assert_eq!(ground(&map, 2, 6, None, walk, 0.0, &[]), Ground::Clear(vec![2, 3, 4, 5]));
        assert_eq!(map.beside_teams(2, 6, 4), 1);
    }

    #[test]
    fn with_nothing_else_left_a_team_joins_where_the_fewest_are_and_then_the_cheapest() {
        let mut map = village(APART);
        for s in [4, 5] {
            map.walked(s, 0.0, 9);
        }
        going(&mut map, 1, 6, 0);
        going(&mut map, 3, 6, 2);
        // One team in each house: the cheaper walk
        assert_eq!(ground(&map, 2, 6, None, walk, 0.0, &[]), Ground::Join(1));
        // A second team in the first house: the other house has the fewest, though it is farther
        map.hold(4, Some(4), 100.0);
        map.post(4, Some(0), 6);
        assert_eq!(ground(&map, 2, 6, None, walk, 0.0, &[]), Ground::Join(3));
    }

    #[test]
    fn a_team_keeps_to_its_house_while_something_there_is_left_that_it_may_go_to() {
        let mut map = village(APART);
        assert_eq!(ground(&map, 2, 6, Some(1), walk, 0.0, &[]), Ground::House(1, vec![2, 3]));
        map.walked(2, 0.0, 2);
        assert_eq!(ground(&map, 2, 6, Some(1), walk, 0.0, &[]), Ground::House(1, vec![3]));
        // Given up: nothing is left there that it may go to
        assert!(matches!(ground(&map, 2, 6, Some(1), walk, 0.0, &[(2, 3, GIVEN_UP)]), Ground::Clear(_)));
    }

    #[test]
    fn in_a_shared_house_a_team_takes_a_room_away_from_the_others() {
        // Rooms 0 and 1 of the first house side by side, 2 and 3 far off and in it too
        let mut map = village([0.0, 500.0, 6000.0, 9000.0, 12000.0, 15000.0]);
        map.set_houses(vec![Some(0), Some(0), Some(0), Some(0), None, None]);
        going(&mut map, 1, 6, 0);
        assert_eq!(near_pick(&map, 2, 6, &[1, 2, 3], &[1, 2, 3], &[], walk), Some((2, "order")));
        assert_eq!(near_pick(&map, 2, 6, &[1], &[1], &[], walk), Some((1, "order")));
    }

    #[test]
    fn a_team_of_one_man_does_not_keep_two_or_more_out_of_its_house_but_keeps_its_sector() {
        let mut map = village(APART);
        going(&mut map, 1, 1, 0);
        assert_eq!(ground(&map, 2, 2, None, walk, 0.0, &[]), Ground::Clear(vec![1, 2, 3, 4, 5]));
        // To another team of one man it does
        assert_eq!(ground(&map, 2, 1, None, walk, 0.0, &[]), Ground::Clear(vec![2, 3, 4, 5]));
    }

    #[test]
    fn a_choice_among_several_takes_the_first_clear_one_and_else_the_least_crowded() {
        let mut map = village(APART);
        going(&mut map, 1, 6, 0);
        assert_eq!(choose(&map, 2, 6, None, &[1, 3, 2], walk), Some(3));
        assert_eq!(choose(&map, 2, 6, None, &[1], walk), Some(1));
        assert_eq!(choose(&map, 2, 6, None, &[], walk), None);
    }

    fn a_house_with_two_doors() -> SweepMap {
        let mut m = village([0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let door = |house, x: f32, k: u32| houses::Doorway { house, portal: Some(k), links: vec![(k, k + 1)], mids: vec![[x, 0.0, 0.0]] };
        m.set_doorways(vec![door(0, 0.0, 0), door(0, 2000.0, 2)]);
        m
    }

    #[test]
    fn a_doorway_another_team_went_through_or_goes_to_is_theirs() {
        let mut m = a_house_with_two_doors();
        m.pass(1, [50.0, 0.0, 0.0]);
        m.pass(1, [1000.0, 0.0, 0.0]);
        m.intend(2, Some(1));
        assert_eq!((m.used_by_others(3), m.used_by_others(1), m.used_by_others(2)), (vec![0, 1], vec![1], vec![0]));
        // Where a team goes changes with its pick; where it went stays while it searches
        m.intend(2, None);
        assert_eq!(m.used_by_others(3), vec![0]);
        m.keep_only(&[2, 3]);
        assert!(m.used_by_others(3).is_empty());
    }

    #[test]
    fn a_death_by_a_doorway_marks_it_for_two_minutes() {
        let mut m = a_house_with_two_doors();
        // A man first heard of dead has not died here; one who was on his feet has
        m.man(7, false, [2000.0, 0.0, 100.0], 10.0);
        assert!(m.killed(10.0).is_empty() && m.fresh_falls().is_empty());
        m.man(5, true, [2000.0, 0.0, 300.0], 10.0);
        m.man(5, false, [2000.0, 0.0, 300.0], 11.0);
        m.man(5, false, [2000.0, 0.0, 300.0], 12.0);
        assert_eq!(m.fresh_falls(), [1]);
        assert_eq!((m.killed(100.0), m.killed(132.0)), (vec![1], vec![]));
        m.begin_tick();
        assert!(m.fresh_falls().is_empty());
    }

    #[test]
    fn a_team_that_stops_searching_holds_no_house() {
        let mut map = village(APART);
        going(&mut map, 1, 6, 0);
        map.keep_only(&[2]);
        assert_eq!(map.crowd(2, 6, None, 1), 0);
    }
}
