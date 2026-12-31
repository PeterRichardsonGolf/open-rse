//! The lobby of the players on one PC: who has which place and team, and why the game cannot start yet. It draws
//! nothing and sends nothing; the page shows it, and a server can hold it as it is.
//! par+: splitscreen

pub use crate::pad::detect::PadId;

/// The most players on one PC: a screen has four quarters
pub const PLACES: usize = 4;

/// The game the lobby is for. In a hunt each player leads a team of the plan; in Team Survival each has a side
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hunt,
    TeamSurvival,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    /// None: the commander with keyboard and mouse alone
    pub pad: Option<PadId>,
    /// His team of the plan, from 0; in Team Survival his side, 0 or 1
    pub team: usize,
    /// His controller is off or unplugged
    pub lost: bool,
}

/// Why PLAY is off
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Starting,
    /// The controller of the player in this place is lost
    Lost(usize),
    /// Fewer than two teams have men
    OneTeam,
    /// The commander is the only player
    Alone,
    /// This side has no player
    EmptySide(usize),
}

/// The players of one PC, who come and leave together: a party. Place 0 is the commander's.
#[derive(Clone, Debug)]
pub struct Lobby {
    pub party: u32,
    pub kind: Kind,
    pub places: [Option<Player>; PLACES],
    /// Which teams of the plan the commander gave men to
    pub teams_with_men: [bool; 4],
    pub starting: bool,
}

impl Lobby {
    pub fn new(party: u32, kind: Kind, commander: Option<PadId>, teams_with_men: [bool; 4]) -> Lobby {
        let mut l = Lobby { party, kind, places: Default::default(), teams_with_men, starting: false };
        let team = l.free_team().unwrap_or(0);
        l.places[0] = Some(Player { pad: commander, team, lost: false });
        l
    }

    fn players(&self) -> impl Iterator<Item = &Player> {
        self.places.iter().flatten()
    }

    pub fn on_side(&self, side: usize) -> usize {
        self.players().filter(|p| p.team == side).count()
    }

    /// Each player leads a team of the plan, so there are no more of them than teams with men
    pub fn room(&self) -> usize {
        self.teams_with_men.iter().filter(|&&men| men).count()
    }

    /// Whether a player can have this team of a hunt now
    fn open(&self, team: usize) -> bool {
        self.teams_with_men[team] && self.on_side(team) == 0
    }

    /// The team one more player gets, or none when there is no room for him
    pub fn free_team(&self) -> Option<usize> {
        match self.kind {
            Kind::Hunt => (0..self.teams_with_men.len()).find(|&t| self.open(t)),
            Kind::TeamSurvival => (self.players().count() < self.room()).then(|| usize::from(self.on_side(1) < self.on_side(0))),
        }
    }

    /// A press on `pad`: its own lost place again, else another lost player's, else the lowest free one. The place it
    /// took, none if it has one already or there is no room
    pub fn join(&mut self, pad: PadId) -> Option<usize> {
        let own = self.places.iter().position(|p| p.as_ref().is_some_and(|p| p.pad.as_ref() == Some(&pad)));
        let lost = |p: &Option<Player>| p.as_ref().is_some_and(|p| p.lost);
        let place = match own {
            Some(i) if !lost(&self.places[i]) => return None,
            Some(i) => Some(i),
            None => self.places.iter().position(lost),
        };
        if let Some(i) = place {
            if let Some(p) = &mut self.places[i] {
                (p.pad, p.lost) = (Some(pad), false);
            }
            return Some(i);
        }
        let i = self.places.iter().position(Option::is_none)?;
        let team = self.free_team()?;
        self.places[i] = Some(Player { pad: Some(pad), team, lost: false });
        Some(i)
    }

    /// The player in `place` leaves; the others stay where they are. The commander does not
    pub fn leave(&mut self, place: usize) {
        if (1..PLACES).contains(&place) {
            self.places[place] = None;
        }
    }

    /// Left (less than 0) or right: the next free team that way, or in Team Survival the other side
    pub fn change(&mut self, place: usize, dir: i32) {
        let Some(at) = self.places.get(place).and_then(|p| p.as_ref()).map(|p| p.team) else { return };
        let to = match self.kind {
            Kind::TeamSurvival => Some(1 - at),
            Kind::Hunt if dir < 0 => (0..at).rev().find(|&t| self.open(t)),
            Kind::Hunt => (at + 1..self.teams_with_men.len()).find(|&t| self.open(t)),
        };
        if let (Some(to), Some(p)) = (to, &mut self.places[place]) {
            p.team = to;
        }
    }

    /// Whether a player who is in has another team or side to go to
    pub fn can_change(&self) -> bool {
        self.kind == Kind::TeamSurvival || self.free_team().is_some()
    }

    fn set_lost(&mut self, pad: &PadId, lost: bool) {
        for p in self.places.iter_mut().flatten().filter(|p| p.pad.as_ref() == Some(pad)) {
            p.lost = lost;
        }
    }

    pub fn lose(&mut self, pad: &PadId) {
        self.set_lost(pad, true);
    }

    /// A lost controller is on again: its player goes on without a press
    pub fn found(&mut self, pad: &PadId) {
        self.set_lost(pad, false);
    }

    /// The commander gives up on a lost controller: its place is free
    pub fn free(&mut self, place: usize) {
        if self.places.get(place).and_then(|p| p.as_ref()).is_some_and(|p| p.lost) {
            self.leave(place);
        }
    }

    /// The commander changed the teams on their own pages. A player whose team has no men left gets the first free
    /// one, and is out when there is none; the commander is served first and stays in any case
    pub fn set_teams(&mut self, teams_with_men: [bool; 4]) {
        self.teams_with_men = teams_with_men;
        match self.kind {
            Kind::Hunt => {
                for i in 0..PLACES {
                    let Some(p) = &self.places[i] else { continue };
                    if teams_with_men[p.team] {
                        continue;
                    }
                    match (self.free_team(), &mut self.places[i]) {
                        (Some(t), Some(p)) => p.team = t,
                        _ => self.leave(i),
                    }
                }
            }
            Kind::TeamSurvival => {
                for i in (1..PLACES).rev() {
                    if self.players().count() > self.room() {
                        self.leave(i);
                    }
                }
            }
        }
    }

    /// Why the game cannot start, the first reason of several; none when PLAY is on
    pub fn hold(&self) -> Option<Hold> {
        if self.starting {
            return Some(Hold::Starting);
        }
        if let Some(i) = self.places.iter().position(|p| p.as_ref().is_some_and(|p| p.lost)) {
            return Some(Hold::Lost(i));
        }
        if self.room() < 2 {
            return Some(Hold::OneTeam);
        }
        if self.players().count() < 2 {
            return Some(Hold::Alone);
        }
        match self.kind {
            Kind::Hunt => None,
            Kind::TeamSurvival => (0..2).find(|&side| self.on_side(side) == 0).map(Hold::EmptySide),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(n: u32) -> PadId {
        PadId(format!("pad{n}"))
    }

    fn hunt(teams: [bool; 4]) -> Lobby {
        Lobby::new(1, Kind::Hunt, Some(pad(0)), teams)
    }

    fn teams(l: &Lobby) -> [Option<usize>; PLACES] {
        std::array::from_fn(|i| l.places[i].as_ref().map(|p| p.team))
    }

    #[test]
    fn joining_takes_the_lowest_free_place_and_the_first_free_team() {
        let mut l = hunt([true; 4]);
        assert_eq!([l.join(pad(1)), l.join(pad(2))], [Some(1), Some(2)]);
        assert_eq!(teams(&l), [Some(0), Some(1), Some(2), None]);
        assert_eq!(l.join(pad(1)), None, "a controller has one place");
        assert_eq!([l.join(pad(3)), l.join(pad(4))], [Some(3), None], "four places");
    }

    #[test]
    fn a_team_without_men_has_no_player() {
        let mut l = hunt([true, false, true, false]);
        assert_eq!([l.join(pad(1)), l.join(pad(2))], [Some(1), None]);
        assert_eq!(teams(&l), [Some(0), Some(2), None, None]);
        assert_eq!(teams(&hunt([false, true, true, false]))[0], Some(1), "nor the commander");
    }

    #[test]
    fn changing_passes_over_taken_teams_and_stops_at_the_ends() {
        let mut l = hunt([true, true, false, true]);
        l.join(pad(1));
        l.change(0, 1);
        assert_eq!(teams(&l), [Some(3), Some(1), None, None], "past the taken one and the one with no men");
        l.change(0, 1);
        assert_eq!(teams(&l)[0], Some(3), "no wrapping");
        l.change(1, 1);
        assert_eq!(teams(&l)[1], Some(1));
        l.change(2, 1);
        assert_eq!(teams(&l)[2], None, "a free place has nothing to change");
    }

    #[test]
    fn leaving_moves_nobody() {
        let mut l = hunt([true; 4]);
        l.join(pad(1));
        l.join(pad(2));
        l.leave(1);
        assert_eq!(teams(&l), [Some(0), None, Some(2), None]);
        assert_eq!(l.join(pad(3)), Some(1));
        l.leave(0);
        assert!(l.places[0].is_some(), "the commander does not leave his own lobby");
    }

    #[test]
    fn a_lost_players_place_goes_to_the_next_pad() {
        let mut l = hunt([true; 4]);
        l.join(pad(1));
        l.join(pad(2));
        l.lose(&pad(1));
        assert_eq!(l.hold(), Some(Hold::Lost(1)));
        assert_eq!(l.join(pad(9)), Some(1));
        assert_eq!((teams(&l)[1], l.hold()), (Some(1), None));
        assert_eq!(l.places[1].as_ref().and_then(|p| p.pad.clone()), Some(pad(9)));
    }

    #[test]
    fn a_lost_controller_that_is_back_has_its_own_place_again() {
        let mut l = hunt([true; 4]);
        l.join(pad(1));
        l.join(pad(2));
        l.lose(&pad(1));
        l.lose(&pad(2));
        l.found(&pad(2));
        assert_eq!(l.hold(), Some(Hold::Lost(1)));
        assert_eq!(l.join(pad(1)), Some(1), "a press does it too");
        assert_eq!(l.hold(), None);
    }

    #[test]
    fn only_a_lost_place_is_freed_and_never_the_commanders() {
        let mut l = hunt([true; 4]);
        l.join(pad(1));
        l.free(1);
        assert!(l.places[1].is_some(), "his controller is on");
        l.lose(&pad(1));
        l.free(1);
        assert!(l.places[1].is_none());
        l.lose(&pad(0));
        l.free(0);
        assert_eq!(l.hold(), Some(Hold::Lost(0)));
    }

    #[test]
    fn hold_says_the_first_reason() {
        let mut l = hunt([true, false, false, false]);
        assert_eq!(l.hold(), Some(Hold::OneTeam));
        l.lose(&pad(0));
        assert_eq!(l.hold(), Some(Hold::Lost(0)));
        l.found(&pad(0));
        l.set_teams([true; 4]);
        assert_eq!(l.hold(), Some(Hold::Alone));
        l.join(pad(1));
        assert_eq!(l.hold(), None);
        l.starting = true;
        assert_eq!(l.hold(), Some(Hold::Starting));
    }

    #[test]
    fn emptying_a_team_moves_its_player_or_puts_him_out() {
        let mut l = hunt([true, true, true, false]);
        l.join(pad(1));
        l.join(pad(2));
        l.set_teams([true, false, true, true]);
        assert_eq!(teams(&l), [Some(0), Some(3), Some(2), None], "those whose teams have men stay");
        l.set_teams([false, true, true, false]);
        assert_eq!(teams(&l), [Some(1), None, Some(2), None], "the commander is served first");
        l.set_teams([false; 4]);
        assert!(l.places[0].is_some() && l.places[2].is_none(), "the commander stays in the lobby");
        assert_eq!(l.hold(), Some(Hold::OneTeam));
    }

    #[test]
    fn sides_fill_evenly() {
        let mut l = Lobby::new(1, Kind::TeamSurvival, Some(pad(0)), [true; 4]);
        for n in 1..4 {
            l.join(pad(n));
        }
        assert_eq!(teams(&l), [Some(0), Some(1), Some(0), Some(1)]);
        l.change(1, 1);
        l.change(3, -1);
        assert_eq!((teams(&l), l.hold()), ([Some(0); 4], Some(Hold::EmptySide(1))));
        l.change(0, 1);
        assert_eq!((teams(&l)[0], l.hold()), (Some(1), None), "either way is the other side");
        l.set_teams([true, true, true, false]);
        assert_eq!(teams(&l)[3], None, "as many players as teams with men");
    }
}
