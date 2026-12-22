//! What the cheat words do in the game (see `cheats`): the once-only effects, and the lines
//! they print. The switches themselves (god, the brains, the victory conditions, the shadow)
//! are read where they act: `hurt_player`, `terrorists`, `rules_tick`, the squad's tick.

use super::{Event, Sim};
use crate::cheats::{Code, Line};

impl Sim {
    /// Takes a typed line of cheat words in, for the man played `me`: each word's switch moves
    /// and its effect is done, and the messages come back in the order of the word list.
    pub fn apply_cheats(&mut self, line: Line, me: usize) -> Vec<String> {
        self.cheats.played = me;
        let mut said = Vec::new();
        for code in line.codes() {
            let message = self.cheats.accept(code);
            if !message.is_empty() {
                said.push(message.to_string());
            }
            match code {
                Code::FiveFingerDiscount => {
                    let loadout = self.loadout;
                    if let Some(p) = self.players.get_mut(me) {
                        p.refill(loadout);
                    }
                }
                Code::Death => self.cheat_death(me),
                _ => {}
            }
        }
        said
    }

    /// The man played dies where he stands, god mode or not
    fn cheat_death(&mut self, me: usize) {
        if !self.players.get(me).is_some_and(|p| p.active && p.respawn_at.is_none()) {
            return;
        }
        let (god, kept) = (self.god, self.cheats);
        self.god = false;
        self.cheats = Default::default();
        let events: Vec<Event> = self.strike_dead(me);
        (self.god, self.cheats) = (god, kept);
        self.queued.extend(events);
    }
}
