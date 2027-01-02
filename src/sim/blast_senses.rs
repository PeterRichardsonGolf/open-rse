//! What a blast does to a man's senses (`Sim::blast_senses`), for every man alike: the level and the time of its
//! stun, the kick to his aim, what an operative sees and hears of it, and the motion it leaves him playing. Each of
//! the points of him that a blast passes counts in turn (`Sim::blast_sense`); the motion and what he sees come once,
//! after the last (`Sim::blast_sense_end`).

use super::*;
use crate::ecm::Stun;
use crate::equipment::MotionClass;
use crate::gfcm::Effect;
use original_ai::{OPERATIVE_STUN_SECONDS, StunSource, stun_length};

/// How near the blast a point of a man is, by the ranges of the blast's zone: within its full blast, within its
/// kill, wounded or stunned range, or past them all
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    Full,
    Within,
    Beyond,
}

impl Reach {
    pub(super) fn of(zone: &crate::ecm::Zone, meters: f32) -> Reach {
        if meters <= zone.full_blast {
            Reach::Full
        } else if meters <= zone.blast_kill.max(zone.blast_wounded).max(zone.blast_stunned) {
            Reach::Within
        } else {
            Reach::Beyond
        }
    }
}

/// What one blast has done to one man's senses so far
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Senses {
    /// The level the last point left, 1 stunned or 2 dazed, 0 none yet
    mark: u8,
    wounded: bool,
    full: bool,
    within: bool,
    /// An operative was left a level, with a time
    felt: bool,
}

/// What a blast or a flash has a man play
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum BlastMotion {
    /// The flinch of a bullet, or the rest pose
    Flinch(Option<&'static str>),
    /// The reaction of a man stunned and not wounded
    Stun(&'static str),
}

/// The level of the chart's `stun`: 0 none, 1 stunned, 2 dazed
fn carried(stun: Stun) -> u8 {
    match stun {
        Stun::Nothing => 0,
        Stun::Stunned => 1,
        Stun::Dazed | Stun::Wounded => 2,
    }
}

impl Sim {
    /// The level a point's chart results give and its health result, every second `wounded` of the stun chart a
    /// wound, as for a bullet
    pub(super) fn blast_chart(&mut self, who: Actor, stun: Stun, health: Effect) -> (u8, Effect) {
        if stun != Stun::Wounded {
            return (carried(stun), health);
        }
        let count = match who {
            Actor::Player(i) => &mut self.players[i].stun_wounds,
            Actor::Npc(i) => &mut self.npcs[i].health.stun_wounds,
        };
        *count = count.saturating_add(1);
        if *count > 1 && health == Effect::Nothing {
            *count = 0;
            return (2, Effect::Wounded);
        }
        (2, health)
    }

    /// Whether `who` is down, whom a blast's stun leaves alone
    fn senseless(&self, who: Actor) -> bool {
        match who {
            Actor::Player(i) => self.players[i].respawn_at.is_some(),
            Actor::Npc(i) => self.npcs[i].health.is_dead() || !self.npcs[i].in_play(),
        }
    }

    /// The level `level` for `who`, never weaker than what he has, and his time `seconds` from now: a dazed one that
    /// runs out is stunned for the stunned time after
    fn write_blast_stun(&mut self, who: Actor, level: u8, seconds: f32) {
        let now = self.time;
        let level = self.stun_level(who).max(level);
        if level == 0 {
            return;
        }
        let after = match who {
            Actor::Player(_) => OPERATIVE_STUN_SECONDS,
            Actor::Npc(_) => stun_length(StunSource::NearBlast, 1),
        };
        let until = now + seconds;
        let (dazed, stunned) = if level == 2 { (until, until + after) } else { (now, until) };
        match who {
            Actor::Player(i) => (self.players[i].dazed_until, self.players[i].stunned_until) = (dazed, stunned),
            Actor::Npc(i) => match self.npcs[i].mind.as_mut() {
                Some(m) => {
                    (m.stun_level, m.stun_source, m.stun_ends) = (level, StunSource::NearBlast, until);
                    m.spread_stunned = true;
                }
                None => (self.npcs[i].dazed_until, self.npcs[i].stunned_until) = (dazed, stunned),
            },
        }
    }

    /// The level a point past every range writes over a stun he has, with no time of its own: the running one stands
    fn raise_blast_stun(&mut self, who: Actor, level: u8) {
        let had = self.stun_level(who);
        if had == 0 || level <= had {
            return;
        }
        match who {
            Actor::Player(i) => {
                let p = &mut self.players[i];
                (p.dazed_until, p.stunned_until) = (p.stunned_until, p.stunned_until + OPERATIVE_STUN_SECONDS);
            }
            Actor::Npc(i) => match self.npcs[i].mind.as_mut() {
                Some(m) => m.stun_level = level,
                None => {
                    let n = &mut self.npcs[i];
                    (n.dazed_until, n.stunned_until) = (n.stunned_until, n.stunned_until + stun_length(StunSource::NearBlast, 1));
                }
            },
        }
    }

    /// The level an operative is left at is one less, and a man's time by the level
    fn blast_level(who: Actor, carried: u8) -> (u8, f32) {
        match who {
            Actor::Player(_) => {
                let level = carried.saturating_sub(1);
                (level, if level > 0 { OPERATIVE_STUN_SECONDS } else { 0.0 })
            }
            Actor::Npc(_) => (carried, stun_length(StunSource::NearBlast, carried)),
        }
    }

    /// One point of `who` that a blast passes, `reach` from it on the side `from`: the chart's level `carried` and
    /// the health result `health`. A level left takes the place of an equal or weaker stun and writes the timer, a
    /// wound with none ends the running time (a daze then falls to stunned, for the stunned time), and neither does nothing. A man left dazed, and one wounded with no
    /// level, has his aim kicked. An operative whose one level is taken off him has his running time ended too.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blast_sense(&mut self, who: Actor, senses: &mut Senses, carried: u8, health: Effect, reach: Reach, from: combat::Facing, ev: &mut Vec<Event>) {
        if (carried == 0 && health == Effect::Nothing) || self.senseless(who) {
            return;
        }
        senses.full |= reach == Reach::Full;
        senses.within |= reach == Reach::Within;
        senses.wounded |= health != Effect::Nothing;
        if reach == Reach::Beyond {
            if carried > 0 {
                senses.mark = carried;
                self.raise_blast_stun(who, carried);
            }
            return;
        }
        let (level, seconds) = Self::blast_level(who, carried);
        if level > 0 {
            senses.mark = level;
            senses.felt |= matches!(who, Actor::Player(_));
        }
        // (A level an operative's step down takes away writes the timer as any other point does)
        self.write_blast_stun(who, level, seconds);
        if level == 2 || (level == 0 && health == Effect::Wounded) {
            let has = self.stun_level(who);
            let kick = self.stun_kick(who, has, combat::BodyPart::Torso, from);
            if let Actor::Player(player) = who {
                ev.push(Event::Stunned { player, level: 0, kick });
            }
        }
    }

    /// The stun alone of a blast whose harm is judged elsewhere (the fragments'): no kick and no motion of its own.
    /// Whether an operative was left a level.
    pub(crate) fn blast_sense_bare(&mut self, who: Actor, stun: Stun, ev: &mut Vec<Event>) -> bool {
        let (level, seconds) = Self::blast_level(who, carried(stun));
        if level == 0 || self.senseless(who) {
            return false;
        }
        self.write_blast_stun(who, level, seconds);
        ev.push(Event::Log(format!("t={:.2} blast stun {level} on {who:?}", self.time)));
        matches!(who, Actor::Player(_))
    }

    /// What an operative sees and hears of a blast that leaves him a level: what a strong flash gives him, with no
    /// afterimage of its own (one that waits begins when the white ends)
    pub(super) fn blast_felt(&self, player: usize, point: V3, ev: &mut Vec<Event>) {
        ev.push(Event::PlayerFlash { player, seconds: grenade::blind_seconds(crate::ecm::Flash::Weak), whiteout: 0.0, point });
    }

    /// The side of a man standing as `place` that a blast at `c` is on. He is judged as he stood before it: the
    /// kicks of its points turn him.
    pub(super) fn blast_from(place: &combat::Placement, c: V3) -> combat::Facing {
        place.facing_of_shot(unit3([place.pos[0] - c[0], 0.0, place.pos[2] - c[2]]))
    }

    /// The motion a flash that left `who` at `level` has him play (`blast_senses`), by the rule a blast's level has.
    /// A terrorist with no wound plays the flash's own already (`Sim::stun_terrorist`).
    pub(super) fn flash_motion(&mut self, who: Actor, level: u8, c: V3) {
        if !self.blast_senses || self.senseless(who) {
            return;
        }
        let place = match who {
            Actor::Player(i) => self.placement(i),
            Actor::Npc(i) => self.npc_placement(i),
        };
        let from = Self::blast_from(&place, c);
        let senses = Senses { mark: level, within: true, ..Senses::default() };
        match self.blast_motion(who, &senses, from) {
            Some(BlastMotion::Stun(_)) if matches!(who, Actor::Npc(_)) => {}
            Some(motion) => self.play_blast_motion(who, motion, None),
            None => {}
        }
    }

    /// After the last point of `who`: what an operative sees and hears of it, and the motion it leaves him, if any
    pub(super) fn blast_sense_end(&mut self, who: Actor, senses: &Senses, from: combat::Facing, point: V3, ev: &mut Vec<Event>) -> Option<BlastMotion> {
        if self.senseless(who) {
            return None;
        }
        if let (Actor::Player(player), true) = (who, senses.felt) {
            self.blast_felt(player, point, ev);
        }
        self.blast_motion(who, senses, from)
    }

    /// The motion a level or a wound of a blast or a flash leaves `who`: the stun's own for a man not wounded and
    /// past the full blast, else the flinch of a bullet (none for a man only stunned)
    pub(super) fn blast_motion(&self, who: Actor, senses: &Senses, from: combat::Facing) -> Option<BlastMotion> {
        if senses.mark == 0 && !senses.wounded {
            return None;
        }
        let level = self.stun_level(who);
        let hurt = senses.wounded || match who {
            Actor::Player(i) => self.players[i].wounds > 0 || self.players[i].hp < PLAYER_HP,
            Actor::Npc(i) => self.npcs[i].health.wounds > 0,
        };
        if hurt || senses.full || !senses.within {
            let flinches = level == 2 || (level == 0 && senses.wounded);
            return Some(BlastMotion::Flinch(flinches.then(|| self.flinch_of(who, combat::BodyPart::Torso, from)).flatten()));
        }
        if level == 0 || senses.mark == 0 {
            return None;
        }
        let motion = match who {
            Actor::Player(i) => original_ai::OPERATIVE_STUN_MOTIONS[usize::from(self.players[i].player.crouched)],
            Actor::Npc(i) => {
                let n = &self.npcs[i];
                if !matches!(n.class, MotionClass::Terrorist | MotionClass::Terrorist2 | MotionClass::Hostage) {
                    return None;
                }
                original_ai::stun_motion(senses.mark, terrorist::kneels(n.stance))
            }
        };
        Some(BlastMotion::Stun(motion))
    }

    /// Has `who` play `motion`, in place of what the blast's harm set him playing: `before` is what a character
    /// played before it. A motion the game's files lack is not played. A player's flinch on a wound goes with his
    /// hurt (`Sim::ruled_flinch`), so this sets it only where nothing hurt him.
    pub(super) fn play_blast_motion(&mut self, who: Actor, motion: BlastMotion, before: Option<combat::NpcState>) {
        let now = self.time;
        let has = |sim: &Sim, m: &str| sim.characters.as_ref().is_none_or(|c| c.motions.contains_key(m));
        match (who, motion) {
            (Actor::Player(i), BlastMotion::Stun(m) | BlastMotion::Flinch(Some(m))) if has(self, m) => {
                self.players[i].hit = Some(Struck { motion: m, start: now, zone: 0 });
            }
            (Actor::Npc(i), BlastMotion::Stun(m)) if has(self, m) => {
                let n = &mut self.npcs[i];
                n.gesture = Some((m, now));
                n.health.state = before.unwrap_or(n.health.state);
            }
            (Actor::Npc(i), BlastMotion::Flinch(flinch)) => {
                let flinch = flinch.filter(|&m| has(self, m));
                let n = &mut self.npcs[i];
                let rest = before.unwrap_or(combat::NpcState::Idle);
                n.gesture = None;
                n.health.state = flinch.map_or(rest, |motion| combat::NpcState::Reacting { motion, start: now });
            }
            _ => {}
        }
    }
}
