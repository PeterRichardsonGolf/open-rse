//! A bullet's stun, with or without armor (`Sim::bullet_stun`), for every man alike: the level its hit leaves
//! him at, the time that runs, the kick to his aim and the flinch he plays. What a stunned or dazed man cannot
//! do is asked of `held_by_stun` where it is done.

use super::*;
use crate::ecm::Stun;
use crate::equipment::MotionClass;
use crate::gfcm::Effect;
use original_ai::{StunSource, stun_length};

/// A wound of the health result, or worse: none is `no effect`
fn health(effect: Option<Effect>) -> Effect {
    effect.unwrap_or(Effect::Nothing)
}

/// The kick's degrees each way, the least and the most: a man it leaves dazed
const DAZED_KICK: (f32, f32) = (15.0, 20.0);
/// And any other it kicks, who is wounded
const WOUNDED_KICK: (f32, f32) = (20.0, 30.0);

/// A look angle's signed degrees: -180 up to 180
pub(crate) fn signed_degrees(angle: u16) -> f32 {
    let d = dequantize(angle);
    if d >= 180.0 { d - 360.0 } else { d }
}

impl Sim {
    /// How stunned `who` is now: 0 not, 1 stunned, 2 dazed, whatever stunned him
    pub(crate) fn stun_level(&self, who: Actor) -> u8 {
        let timed = |dazed: f32, stunned: f32| if self.time < dazed { 2 } else { u8::from(self.time < stunned) };
        match who {
            Actor::Player(i) => self.players.get(i).map_or(0, |p| timed(p.dazed_until, p.stunned_until)),
            Actor::Npc(i) => self.npcs.get(i).map_or(0, |n| n.mind.as_ref().map_or_else(|| timed(n.dazed_until, n.stunned_until), |m| m.stun_level)),
        }
    }

    /// Whether a stun or daze keeps `who` from what a stunned man cannot do: shooting and throwing, reloading and
    /// changing gun, working a door or a device, and climbing. He still walks.
    pub(crate) fn held_by_stun(&self, who: Actor) -> bool {
        self.bullet_stun && self.stun_level(who) > 0
    }

    /// A bullet's hit on the `part` of `who`, from the side `from`, whose stun chart said `stun` and kill chart
    /// `effect`: the health result it has, a wound for every second `wounded` of the stun chart, and the flinch he
    /// plays, if any. It leaves him at the stronger of its stun and his own, whose time starts over at the length
    /// of this hit's (none for a hit that stuns nobody), and kicks his aim.
    pub(crate) fn bullet_stun_hit(&mut self, who: Actor, part: combat::BodyPart, from: combat::Facing, stun: Stun, effect: Option<Effect>, ev: &mut Vec<Event>) -> (Option<Effect>, Option<&'static str>) {
        let mut result = health(effect);
        if !self.bullet_stun || (stun == Stun::Nothing && result == Effect::Nothing) {
            return (effect, None);
        }
        let carried = match stun {
            Stun::Nothing => 0,
            Stun::Stunned => 1,
            Stun::Dazed => 2,
            Stun::Wounded => {
                let count = match who {
                    Actor::Player(i) => &mut self.players[i].stun_wounds,
                    Actor::Npc(i) => &mut self.npcs[i].health.stun_wounds,
                };
                *count = count.saturating_add(1);
                if *count > 1 && result == Effect::Nothing {
                    *count = 0;
                    result = Effect::Wounded;
                }
                2
            }
        };
        let level = self.stun_level(who).max(carried);
        let named = match stun {
            Stun::Nothing => "none",
            Stun::Stunned => "stunned",
            Stun::Dazed => "dazed",
            Stun::Wounded => "wounded",
        };
        self.note(Trace::Stun { t: self.time, victim: who, stun: named, level, wound: result != health(effect) });
        if level > 0 {
            self.write_stun(who, level, self.time + stun_length(StunSource::Blast, carried));
        }
        let kick = if carried == 2 || result == Effect::Wounded {
            self.stun_kick(who, level, part, from)
        } else {
            [0.0; 2]
        };
        if let Actor::Player(player) = who {
            let level = if carried > 0 { level } else { 0 };
            if level > 0 || kick != [0.0; 2] {
                ev.push(Event::Stunned { player, level, kick });
            }
        }
        // The flinch is a dazed man's, or a wound's on one not stunned
        let flinches = level == 2 || (level == 0 && result == Effect::Wounded);
        let flinch = flinches.then(|| self.flinch_of(who, part, from)).flatten();
        (effect.map(|_| result), flinch)
    }

    /// His stun is `level` until `until`, then a dazed man is stunned for a bullet's stunned time
    pub(super) fn write_stun(&mut self, who: Actor, level: u8, until: f32) {
        let now = self.time;
        let (dazed, stunned) = if level == 2 { (until, until + stun_length(StunSource::Blast, 1)) } else { (now, until) };
        match who {
            Actor::Player(i) => (self.players[i].dazed_until, self.players[i].stunned_until) = (dazed, stunned),
            Actor::Npc(i) => match self.npcs[i].mind.as_mut() {
                Some(m) => (m.stun_level, m.stun_source, m.stun_ends) = (level, StunSource::Blast, until),
                None => (self.npcs[i].dazed_until, self.npcs[i].stunned_until) = (dazed, stunned),
            },
        }
    }

    /// The kick a hit gives `who`, turned on him at once: his degrees of yaw and pitch. Left and up for a hit from
    /// the front or the left, right and up from behind or the right, and down instead of up for one to the legs or
    /// the belly. It is scaled as any turn is by how far his view is magnified.
    pub(super) fn stun_kick(&mut self, who: Actor, level: u8, part: combat::BodyPart, from: combat::Facing) -> [f32; 2] {
        use combat::{BodyPart, Facing};
        let (least, most) = if level == 2 { DAZED_KICK } else { WOUNDED_KICK };
        let right = if matches!(from, Facing::Front | Facing::Left) { -1.0 } else { 1.0 };
        let up = if matches!(part, BodyPart::Abdomen | BodyPart::LeftLeg | BodyPart::RightLeg) { -1.0 } else { 1.0 };
        let mut draw = || least + (most - least) * ((next_rng(&mut self.rng) >> 40) as f32 / (1u64 << 24) as f32);
        // Turn (to his right) and look (up), in degrees
        let (turn, look) = (right * draw(), up * draw());
        let most_pitch = self.handling_look_limit();
        match who {
            Actor::Player(i) => {
                let magnified = self.magnification(i).max(1.0);
                let (turn, look) = (turn / magnified, look / magnified);
                let p = &mut self.players[i];
                // A player's yaw turns to the left as it grows
                let yaw = dequantize(p.look.0) - turn;
                let pitch = (signed_degrees(p.look.1) + look).clamp(-most_pitch, most_pitch);
                let kick = [-turn, pitch - signed_degrees(p.look.1)];
                p.look = (quantize(yaw), quantize(pitch));
                // For a mind that steers by its own look (`net::bot::Bot::think`)
                let now = self.time;
                let before = p.kicked.filter(|k| k.0 == now).map_or([0.0; 2], |k| k.1);
                p.kicked = Some((now, [before[0] + kick[0], before[1] + kick[1]]));
                kick
            }
            Actor::Npc(i) => {
                let n = &mut self.npcs[i];
                // A character's yaw turns to the right as it grows
                n.yaw = (n.yaw + turn).rem_euclid(360.0);
                if let Some(aim) = n.mind.as_mut().and_then(|m| m.aim_dir.as_mut()) {
                    let bearing = aim[0].atan2(aim[2]) + turn.to_radians();
                    let pitch = (aim[1].clamp(-1.0, 1.0).asin().to_degrees() + look).clamp(-most_pitch, most_pitch).to_radians();
                    *aim = [bearing.sin() * pitch.cos(), pitch.sin(), bearing.cos() * pitch.cos()];
                }
                [turn, look]
            }
        }
    }

    /// The flinch `who` plays for a hit to `part` from `from` as he stands: none in a chair, none part way
    /// through a throw
    pub(super) fn flinch_of(&self, who: Actor, part: combat::BodyPart, from: combat::Facing) -> Option<&'static str> {
        let (how, terrorist) = match who {
            Actor::Player(i) => {
                let p = &self.players[i];
                if p.throw.is_some() {
                    return None;
                }
                (combat::Posture { stance: p.player.crouched.then_some(crate::mission::Stance::Squat), ..Default::default() }, false)
            }
            Actor::Npc(i) => {
                let n = &self.npcs[i];
                if n.mind.as_ref().is_some_and(|m| m.throwing()) {
                    return None;
                }
                (self.dying_posture(i), matches!(n.class, MotionClass::Terrorist | MotionClass::Terrorist2))
            }
        };
        combat::stun_flinch(part, from, how, terrorist)
    }

    /// `bullet_stun_hit` for a player's man, whom god mode spares: the health result, and the flinch kept for
    /// `hurt_player_by` in place of its own
    pub(crate) fn player_bullet_stun(&mut self, victim: usize, part: combat::BodyPart, from: combat::Facing, stun: Stun, effect: Option<Effect>, ev: &mut Vec<Event>) -> Option<Effect> {
        let spared = self.god || self.cheats.is_god(victim) || self.players[victim].respawn_at.is_some();
        if !self.bullet_stun || effect.is_none() || spared {
            return effect;
        }
        let (effect, flinch) = self.bullet_stun_hit(Actor::Player(victim), part, from, stun, effect, ev);
        self.ruled_flinch = Some(flinch);
        effect
    }

    /// A bullet's hit on character `i`, the kill chart's `effect` and the stun chart's `stun`: what became of him,
    /// and the health result it had
    pub(crate) fn bullet_into_npc(&mut self, i: usize, hit: &combat::Hit, effect: Option<Effect>, stun: Stun, ev: &mut Vec<Event>) -> (HitResult, Option<Effect>) {
        next_rng(&mut self.rng);
        let roll = (self.rng >> 33) as u32;
        let how = self.dying_posture(i);
        if self.spared_by_hostage_god(i) {
            return (HitResult::Ignored, effect);
        }
        let ruled = self.bullet_stun && effect.is_some() && !self.npcs[i].health.is_dead();
        let (effect, flinch) = if ruled { self.bullet_stun_hit(Actor::Npc(i), hit.part, hit.facing, stun, effect, ev) } else { (effect, None) };
        let before = self.npcs[i].health.state;
        let result = self.npcs[i].health.apply_hit(hit, effect, self.time, roll, how);
        if ruled && result == HitResult::Injured {
            // A motion the game's files lack is not played
            let flinch = flinch.filter(|&m| self.characters.as_ref().is_none_or(|c| c.motions.contains_key(m)));
            self.npcs[i].health.state = flinch.map_or(before, |motion| combat::NpcState::Reacting { motion, start: self.time });
        }
        (result, effect)
    }
}
