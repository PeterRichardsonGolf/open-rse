//! What the players' controllers do on the PLAYERS page, and what the page says by PLAY. It draws nothing.
//! par+: splitscreen

use super::focus::{Action, Dir};
use crate::net::party::{Hold, Kind, Lobby, PLACES, PadId};
use crate::net::seats::{Backup, men_coming};

/// The buttons of the page's last row, which the commander's ring walks
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foot {
    Back,
    /// How many men of the AI come along: the next choice
    Backup,
    /// Free the lost player's place: there only while a controller is lost
    Free,
    Play,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    /// Light the bar of the player in this place for a moment
    Light(usize),
    /// To the page before
    Back,
    Play,
}

pub struct Page {
    pub lobby: Lobby,
    pub backup: Backup,
    /// How many men each team has
    pub men: [usize; 4],
    /// Where the commander's ring is; none until they go down to the last row
    pub ring: Option<Foot>,
    /// The place whose bar is lit for a moment: "which one am I?"
    pub lit: Option<usize>,
    /// Why the last PLAY did not start
    pub problem: Option<String>,
}

impl Page {
    pub fn new(lobby: Lobby) -> Page {
        Page { lobby, backup: Backup::Full, men: [0; 4], ring: None, lit: None, problem: None }
    }

    /// The first place whose lost controller the commander can give up on: any but their own
    fn to_free(&self) -> Option<usize> {
        (1..self.lobby.places.len()).find(|&i| self.lobby.places[i].as_ref().is_some_and(|p| p.lost))
    }

    /// The last row's buttons now, from the left
    pub fn foot(&self) -> Vec<Foot> {
        [Some(Foot::Back), (self.lobby.kind == Kind::Hunt).then_some(Foot::Backup), self.to_free().map(|_| Foot::Free), Some(Foot::Play)].into_iter().flatten().collect()
    }

    /// How many men of the AI come along with the players there are, and whether the game had no place for more; none in a
    /// game without them
    pub fn along(&self) -> Option<(usize, bool)> {
        let teams: Vec<usize> = self.lobby.places.iter().flatten().map(|p| p.team).collect();
        let coming: usize = men_coming(&self.men, &teams, self.backup).iter().sum();
        let full = self.backup == Backup::Full && coming < self.men.iter().sum();
        (self.lobby.kind == Kind::Hunt).then_some((coming.saturating_sub(teams.len()), full))
    }

    /// What one player pressed. `from` is their controller, none the keyboard, which is the commander's
    pub fn act(&mut self, from: Option<&PadId>, a: Action) -> Out {
        if self.lobby.starting {
            return Out::Stay;
        }
        let place = match from {
            None => Some(0),
            Some(pad) => self.lobby.places.iter().position(|p| p.as_ref().is_some_and(|p| p.pad.as_ref() == Some(pad) && !p.lost)),
        };
        match (place, a) {
            (Some(0), a) => self.commander(a),
            (Some(p), Action::Move(Dir::Left)) => self.change(p, -1),
            (Some(p), Action::Move(Dir::Right)) => self.change(p, 1),
            (Some(p), Action::Confirm) => Out::Light(p),
            (Some(p), Action::Back) => {
                self.lobby.leave(p);
                Out::Stay
            }
            (None, Action::Confirm) => {
                if let Some(pad) = from {
                    self.lobby.join(pad.clone());
                }
                Out::Stay
            }
            _ => Out::Stay,
        }
    }

    fn change(&mut self, place: usize, dir: i32) -> Out {
        self.lobby.change(place, dir);
        Out::Stay
    }

    fn commander(&mut self, a: Action) -> Out {
        let row = self.foot();
        // The button under the ring may be gone since
        let at = self.ring.map(|r| row.iter().position(|&f| f == r).unwrap_or(0));
        self.ring = at.map(|i| row[i]);
        match (a, at) {
            (Action::Move(Dir::Down), None) => self.ring = Some(Foot::Play),
            (Action::Move(Dir::Up) | Action::Back, Some(_)) => self.ring = None,
            (Action::Move(Dir::Left), Some(i)) => self.ring = Some(row[i.saturating_sub(1)]),
            (Action::Move(Dir::Right), Some(i)) => self.ring = Some(row[(i + 1).min(row.len() - 1)]),
            (Action::Move(Dir::Left), None) => return self.change(0, -1),
            (Action::Move(Dir::Right), None) => return self.change(0, 1),
            (Action::Confirm, None) => return Out::Light(0),
            (Action::Confirm, Some(i)) => return self.press(row[i]),
            (Action::Back | Action::LB, _) => return Out::Back,
            (Action::Start, _) => return self.press(Foot::Play),
            (Action::X, _) => return self.press(Foot::Backup),
            (Action::Y, _) => return self.press(Foot::Free),
            _ => {}
        }
        Out::Stay
    }

    /// A button of the last row, by the ring, its own key or the mouse
    pub fn press(&mut self, f: Foot) -> Out {
        match f {
            Foot::Back => return Out::Back,
            Foot::Backup if self.lobby.kind == Kind::Hunt => self.backup = self.backup.next(),
            Foot::Backup => {}
            Foot::Free => {
                if let Some(i) = self.to_free() {
                    self.lobby.free(i);
                }
                if self.ring == Some(Foot::Free) && self.to_free().is_none() {
                    self.ring = Some(Foot::Back);
                }
            }
            Foot::Play if self.lobby.hold().is_none() => {
                self.lobby.starting = true;
                return Out::Play;
            }
            Foot::Play => {}
        }
        Out::Stay
    }
}

/// What a place of the page shows
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    Taken,
    /// The next to join gets it, and with it this team
    Join(usize),
    Free,
    /// There are fewer teams with men than places; the first of these says so
    NoTeam { first: bool },
}

pub fn seats(l: &Lobby) -> [Seat; PLACES] {
    let mut vacant = l.room().saturating_sub(l.places.iter().flatten().count());
    let (mut next, mut first) = (l.free_team(), true);
    std::array::from_fn(|i| {
        if l.places[i].is_some() {
            return Seat::Taken;
        }
        if vacant == 0 {
            return Seat::NoTeam { first: std::mem::take(&mut first) };
        }
        vacant -= 1;
        next.take().map_or(Seat::Free, Seat::Join)
    })
}

/// A slot's count as the page writes it: "5x30" as "5 x 30", "3" as "x 3"
pub fn spaced(count: &str) -> String {
    match count.split_once('x') {
        Some((n, each)) => format!("{n} x {each}"),
        None if count.is_empty() => String::new(),
        None => format!("x {count}"),
    }
}

/// What the page says beside PLAY: who starts the game, or why it cannot start
pub fn note(hold: Option<Hold>) -> String {
    match hold {
        None => "PLAYER 1 starts the game".to_string(),
        Some(Hold::Starting) => "Starting...".to_string(),
        Some(Hold::Lost(place)) => format!("Turn PLAYER {}'s controller on again", place + 1),
        Some(Hold::OneTeam) => "Put men in another team to play together".to_string(),
        Some(Hold::Alone) => "Press A on another controller to join".to_string(),
        Some(Hold::EmptySide(side)) => format!("{} needs a player", if side == 0 { "Blue" } else { "Gold" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::party::Kind;

    fn pad(n: u32) -> PadId {
        PadId(format!("pad{n}"))
    }

    /// The commander on pad 0, and `more` players on pads 1 and up
    fn page(more: u32) -> Page {
        let mut p = Page::new(Lobby::new(1, Kind::Hunt, Some(pad(0)), [true; 4]));
        for n in 1..=more {
            assert_eq!(p.act(Some(&pad(n)), Action::Confirm), Out::Stay);
        }
        p
    }

    fn teams(p: &Page) -> Vec<Option<usize>> {
        p.lobby.places.iter().map(|p| p.as_ref().map(|p| p.team)).collect()
    }

    #[test]
    fn each_pad_acts_for_its_own_player_only() {
        let mut p = page(1);
        p.act(Some(&pad(1)), Action::Move(Dir::Right));
        assert_eq!(teams(&p), [Some(0), Some(2), None, None]);
        assert_eq!(p.act(Some(&pad(1)), Action::Confirm), Out::Light(1), "which one am I");
        for a in [Action::Move(Dir::Right), Action::Back, Action::Start, Action::Y, Action::LB] {
            assert_eq!(p.act(Some(&pad(7)), a), Out::Stay, "one who is not in only joins");
        }
        assert_eq!(teams(&p), [Some(0), Some(2), None, None]);
    }

    #[test]
    fn b_leaves_but_the_commanders_goes_back() {
        let mut p = page(2);
        assert_eq!(p.act(Some(&pad(1)), Action::Back), Out::Stay);
        assert_eq!(teams(&p), [Some(0), None, Some(2), None]);
        assert_eq!(p.act(Some(&pad(0)), Action::Back), Out::Back);
        assert_eq!(p.act(None, Action::LB), Out::Back, "the keyboard is the commander's");
        assert_eq!(teams(&p), [Some(0), None, Some(2), None], "everyone stays in");
        assert_eq!(p.act(Some(&pad(2)), Action::LB), Out::Stay);
    }

    #[test]
    fn start_from_another_player_does_nothing() {
        let mut p = page(1);
        assert_eq!(p.act(Some(&pad(1)), Action::Start), Out::Stay);
        assert_eq!(p.act(Some(&pad(0)), Action::Start), Out::Play);
    }

    #[test]
    fn a_second_start_does_nothing_while_starting() {
        let mut p = page(1);
        assert_eq!(p.act(Some(&pad(0)), Action::Start), Out::Play);
        for (who, a) in [(0, Action::Start), (0, Action::Back), (1, Action::Back), (3, Action::Confirm)] {
            assert_eq!(p.act(Some(&pad(who)), a), Out::Stay);
        }
        assert_eq!(teams(&p), [Some(0), Some(1), None, None]);
        assert_eq!(page(0).act(None, Action::Start), Out::Stay, "nor alone");
    }

    #[test]
    fn y_frees_a_lost_players_place() {
        let mut p = page(1);
        p.act(Some(&pad(0)), Action::Y);
        assert_eq!(teams(&p)[1], Some(1), "nobody is lost");
        p.lobby.lose(&pad(1));
        p.act(Some(&pad(0)), Action::Y);
        assert_eq!(teams(&p)[1], None);
    }

    #[test]
    fn the_commanders_ring_walks_the_foot_and_changes_no_team() {
        let mut p = page(1);
        let c = pad(0);
        assert_eq!(p.act(Some(&c), Action::Confirm), Out::Light(0));
        p.act(Some(&c), Action::Move(Dir::Down));
        assert_eq!(p.ring, Some(Foot::Play));
        p.act(Some(&c), Action::Move(Dir::Left));
        assert_eq!((p.ring, teams(&p)[0]), (Some(Foot::Backup), Some(0)));
        p.lobby.lose(&pad(1));
        p.act(Some(&c), Action::Move(Dir::Right));
        assert_eq!(p.ring, Some(Foot::Free), "shown only while a controller is lost");
        p.act(Some(&c), Action::Confirm);
        assert_eq!((teams(&p)[1], p.ring), (None, Some(Foot::Back)), "its button is gone, so the ring is on a neighbour");
        assert_eq!(p.act(Some(&c), Action::Back), Out::Stay, "B leaves the row first");
        assert_eq!(p.ring, None);
        p.act(Some(&c), Action::Move(Dir::Down));
        p.act(Some(&c), Action::Move(Dir::Up));
        assert_eq!(p.ring, None);
        p.act(Some(&pad(5)), Action::Confirm);
        p.act(Some(&c), Action::Move(Dir::Down));
        assert_eq!(p.act(Some(&c), Action::Confirm), Out::Play);
    }

    #[test]
    fn x_goes_round_the_ai_backup_and_the_page_counts_who_comes() {
        let mut p = page(1);
        p.men = [4, 4, 4, 2];
        assert_eq!((p.backup, p.along()), (Backup::Full, Some((12, false))), "it starts with everyone");
        p.act(Some(&pad(1)), Action::X);
        assert_eq!(p.backup, Backup::Full, "the commander's choice alone");
        p.act(Some(&pad(0)), Action::X);
        assert_eq!((p.backup, p.along()), (Backup::Partner, Some((2, false))));
        p.act(None, Action::X);
        assert_eq!((p.backup, p.along()), (Backup::None, Some((0, false))));
        p.press(Foot::Backup);
        p.men = [6; 4];
        assert_eq!((p.backup, p.along()), (Backup::Full, Some((22, false))), "teams of six come whole");
        p.men = [8; 4];
        assert_eq!(p.along(), Some((22, true)), "no more than a game has places for");
        let mut sides = Page::new(Lobby::new(1, Kind::TeamSurvival, Some(pad(0)), [true; 4]));
        sides.act(None, Action::X);
        assert_eq!((sides.along(), sides.foot().contains(&Foot::Backup), sides.backup), (None, false, Backup::Full));
    }

    #[test]
    fn a_place_is_taken_next_to_join_free_or_without_a_team() {
        let mut p = page(1);
        assert_eq!(seats(&p.lobby), [Seat::Taken, Seat::Taken, Seat::Join(2), Seat::Free]);
        p.act(Some(&pad(2)), Action::Confirm);
        p.act(Some(&pad(1)), Action::Back);
        assert_eq!(seats(&p.lobby), [Seat::Taken, Seat::Join(1), Seat::Taken, Seat::Free], "the lowest free place is the next");
        let two = Lobby::new(1, Kind::Hunt, None, [true, false, true, false]);
        assert_eq!(seats(&two), [Seat::Taken, Seat::Join(2), Seat::NoTeam { first: true }, Seat::NoTeam { first: false }]);
        let one = Lobby::new(1, Kind::Hunt, None, [true, false, false, false]);
        assert_eq!(seats(&one)[1..], [Seat::NoTeam { first: true }, Seat::NoTeam { first: false }, Seat::NoTeam { first: false }]);
        assert_eq!(seats(&page(3).lobby), [Seat::Taken; 4]);
    }

    #[test]
    fn change_team_is_offered_only_while_there_is_another() {
        assert!(page(2).lobby.can_change());
        assert!(!page(3).lobby.can_change());
        let mut sides = Lobby::new(1, Kind::TeamSurvival, None, [true; 4]);
        (1..4).for_each(|n| drop(sides.join(pad(n))));
        assert!(sides.can_change(), "a side is never full");
    }

    #[test]
    fn a_pairs_mark_is_spaced_out() {
        assert_eq!(spaced("5x30"), "5 x 30");
        assert_eq!(spaced("3"), "x 3");
        assert_eq!(spaced(""), "");
    }

    #[test]
    fn the_notes_are_the_specs() {
        for (hold, says) in [
            (None, "PLAYER 1 starts the game"),
            (Some(Hold::Alone), "Press A on another controller to join"),
            (Some(Hold::Lost(2)), "Turn PLAYER 3's controller on again"),
            (Some(Hold::Lost(0)), "Turn PLAYER 1's controller on again"),
            (Some(Hold::OneTeam), "Put men in another team to play together"),
            (Some(Hold::EmptySide(0)), "Blue needs a player"),
            (Some(Hold::EmptySide(1)), "Gold needs a player"),
            (Some(Hold::Starting), "Starting..."),
        ] {
            assert_eq!(note(hold), says);
        }
    }
}
