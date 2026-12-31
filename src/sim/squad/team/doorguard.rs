//! Par+: the `rainbow_ai` setting. An elite team at a room step's doorway fights the man who comes out at it. The one whose
//! hands the step has (about to throw, setting a charge, shooting a lock) puts it away, takes his gun and fights. One more man
//! covers the doorway if no other man of the stack does. When the fight is over the step starts over, and it waits on fights no
//! longer than a team under fire is held. Part `doorguard`.

use super::*;
use crate::sim::HIT_RADIUS;
use crate::sim::squad::search_run::terrorist_up;

impl Squad {
    fn guards_doors(&self) -> bool {
        self.ai == RainbowAi::Elite && self.switches.doorguard
    }

    /// One man of the team with his gun and no spot of the step's looks at the doorway from where he stands, unless a man with a
    /// spot, other than the two at work, is there and does so already. He is not one who stands between `busy` or `opener` and the doorway; he
    /// fires, or holds for a friend in his line, by the ordinary rules
    pub(super) fn door_cover(&mut self, sim: &Sim, up: &[usize], r: &Running, d: &Doorway, busy: usize, opener: Option<usize>) {
        let works = |slot: usize| slot == busy || Some(slot) == opener;
        // The doorway's middle at the height of a man's own eyes
        let level = |eye: V3| [d.centre[0], eye[1], d.centre[2]];
        let sees = |slot: usize| {
            let eye = sim.eye(slot);
            sim.bot_sight_reach(eye, level(eye)) >= dist3(eye, level(eye)) - HIT_RADIUS
        };
        // A man of the stack counts only once he is at his spot and sees the doorway from it
        let covers = |s: &Spot| !works(s.slot) && alive(sim, s.slot) && Self::at_spots(sim, std::slice::from_ref(s)) && sees(s.slot);
        if !self.guards_doors() || r.spots.iter().any(covers) {
            return;
        }
        // With no charge the one at work is the man who shoots the lock: his line runs to the latch, not the doorway's middle
        let lock = (r.thrower.is_none() && r.opener == Some(busy)).then(|| r.doors.first().map(|&door| lock_point(sim, door))).flatten();
        let in_the_way = |feet: V3| {
            [Some(busy), opener].into_iter().flatten().any(|who| {
                let from = sim.players[who].player.pos;
                let to = lock.filter(|_| who == busy).unwrap_or(d.centre);
                let line = [to[0] - from[0], to[2] - from[2]];
                let rel = [feet[0] - from[0], feet[2] - from[2]];
                let along = (rel[0] * line[0] + rel[1] * line[1]) / (line[0] * line[0] + line[1] * line[1]).max(1.0);
                along > 0.0 && along < 1.0 && (rel[0] - line[0] * along).hypot(rel[1] - line[1] * along) < 2.0 * HIT_RADIUS
            })
        };
        let man = up.iter().copied().filter(|&slot| {
            let p = &sim.players[slot];
            !works(slot) && alive(sim, slot) && !p.equipped_grenade && !in_the_way(p.player.pos) && sees(slot)
        }).min_by_key(|&slot| {
            // One with no friend in his own line before one with; then the nearest
            let eye = sim.eye(slot);
            let blocked = super::super::friend_blocking(sim, slot, eye, level(eye)).is_some();
            (blocked, flat(sim.players[slot].player.pos, d.centre) as u32)
        });
        if let Some(slot) = man {
            self.spots.push(Spot { slot, at: sim.players[slot].player.pos, face: d.centre, pitch: false });
        }
    }

    /// Whether the step stands still this tick for a fight of `busy`'s: he sees a terrorist near enough for the fire rules to let
    /// him shoot, or the fight that began so goes on. One who has given up or is down never counts. When it is over the step starts over (`r` is then a new one)
    pub(super) fn door_fight(&mut self, sim: &mut Sim, r: &mut Running, busy: usize) -> bool {
        if !self.guards_doors() {
            return false;
        }
        let now = sim.time;
        let eye = sim.eye(busy);
        let fought = r.fought;
        let threat = self.members.iter().find(|m| m.slot == busy && m.may_fight).and_then(|m| m.target).filter(|t| {
            // Once he fights it goes on while he holds the man; it begins only on one in his eyes now, and in reach
            let up = terrorist_up(sim, t.npc) && !sim.npcs[t.npc].removed && !sim.npcs[t.npc].mind.as_ref().is_some_and(|m| m.surrendered());
            up && (fought || now - t.seen_at <= 2.0 * TICK && self.fires_from_here(sim, busy, t.npc, t.aim))
        });
        // A step that is in no fight has no stretch of one running: one left by a step called off is let go
        if !fought {
            self.team.door_fight.break_off();
        }
        if self.team.door_fight.step(threat.is_some(), now) {
            if let Some(t) = threat.filter(|_| !fought) {
                r.fought = true;
                r.winding = None;
                sim.release_fire(busy);
                sim.disarm_entry(&[busy], &[]);
                let step = r.item.step.clone();
                self.say(sim, "info", &step, format!("slot {busy} puts it away and fights: a terrorist {:.0} off", dist3(t.aim, eye)));
            }
            return true;
        }
        if fought {
            r.start_over_after_fight(now);
        }
        fought
    }
}
