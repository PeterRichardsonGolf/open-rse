//! The sim's side of `people`: every man's move among the others, the stuck man who walks through
//! people for a while, and the junior man who steps aside, for the player's man, his teammates, the
//! terrorists and the hostages alike (`Sim::human_collision`).

use super::people::{self, Man, Other, Who};
use super::{Input, Sim, V3};
use crate::collision::Player;

/// Whether a body went nowhere: under a ten-thousandth of a unit on every axis
fn still(a: V3, b: V3) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-4)
}

impl Sim {
    /// Man `who`'s body as the others meet it, and whether it collides; none for one gone, down or dead
    pub(super) fn people_body(&self, who: Who) -> Option<(people::Shape, bool)> {
        match who {
            Who::Player(s) => {
                let p = self.players.get(s).filter(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0)?;
                let shape = people::Shape { feet: p.player.pos, radius: super::sweep::RADIUS, height: people::BODY_HEIGHT };
                Some((shape, p.people.collides))
            }
            Who::Npc(i) => {
                let n = self.npcs.get(i).filter(|n| !n.health.is_dead() && !n.removed)?;
                let shape = people::Shape { feet: [n.pos[0], n.floor, n.pos[2]], radius: super::sweep::RADIUS, height: people::BODY_HEIGHT };
                Some((shape, n.people.collides))
            }
        }
    }

    /// Where man `who` is kept in `people_rooms`
    fn people_index(&self, who: Who) -> usize {
        match who {
            Who::Player(s) => s,
            Who::Npc(i) => self.players.len() + i,
        }
    }

    /// The rooms man `who` was in as the tick began (none read: none known)
    fn people_rooms_of(&self, who: Who) -> &[u32] {
        self.people_rooms.get(self.people_index(who)).map_or(&[][..], Vec::as_slice)
    }

    /// A man's collision as last turned off or on takes effect at his own move
    pub(super) fn people_apply_pending(&mut self, who: Who) {
        if let Some(m) = self.man_mut(who) {
            m.apply_pending();
        }
    }

    /// The start of the men's part of a tick: every man's list of the men his move ran into is empty
    /// again, and each man's rooms are read where he stands
    pub(super) fn people_tick_start(&mut self) {
        for p in &mut self.players {
            p.people.bumped.clear();
            p.people.on_ladder = false;
        }
        for n in &mut self.npcs {
            n.people.bumped.clear();
            n.people.stepped = false;
        }
        if self.people_links.is_empty() {
            let mut links: Vec<(u32, u32)> = self.level.portals.portals.iter().filter(|p| p.room != p.opposite_room).flat_map(|p| [(p.room, p.opposite_room), (p.opposite_room, p.room)]).collect();
            links.sort_unstable();
            links.dedup();
            self.people_links = links;
        }
        let men = (0..self.players.len()).map(Who::Player).chain((0..self.npcs.len()).map(Who::Npc));
        let rooms: Vec<Vec<u32>> = men.map(|w| self.people_body(w).map_or_else(Vec::new, |(s, _)| self.line_rooms(s.feet, None))).collect();
        self.people_rooms = rooms;
    }

    /// Every man but `me` a move through the rooms `swept` meets: those in these rooms, and in the
    /// rooms a portal opens from them onto
    fn people_others(&self, me: Who, swept: &[u32]) -> Vec<(Who, Other)> {
        let linked = |a: u32, b: u32| self.people_links.binary_search(&(a, b)).is_ok();
        let all = (0..self.players.len()).map(Who::Player).chain((0..self.npcs.len()).map(Who::Npc));
        all.filter(|&w| w != me && people::meets(swept, self.people_rooms_of(w), linked))
            .filter_map(|w| self.people_body(w).map(|(shape, collides)| (w, Other { shape, collides })))
            .collect()
    }

    /// The rooms a move of man `who` to `to` sweeps: the ones he was in, and the ones at `to`
    fn swept_rooms(&self, who: Who, to: V3) -> Vec<u32> {
        let mut rooms = self.people_rooms_of(who).to_vec();
        for r in self.line_rooms(to, None) {
            if !rooms.contains(&r) {
                rooms.push(r);
            }
        }
        rooms
    }

    /// The floor under a pushed place, a step's reach from `y` (`y` itself when none is)
    fn floor_after_push(&self, at: V3, y: f32) -> f32 {
        self.world.ground_at(at[0], at[2], y + super::nav::STEP).filter(|f| (f - y).abs() <= super::nav::STEP).unwrap_or(y)
    }

    fn man(&self, who: Who) -> Option<&Man> {
        match who {
            Who::Player(s) => self.players.get(s).map(|p| &p.people),
            Who::Npc(i) => self.npcs.get(i).map(|n| &n.people),
        }
    }

    /// Man `who`'s step aside has run out or been refused; it is dropped at his turn (`people_tick`)
    fn end_yield(&mut self, who: Who) {
        if let Some(m) = self.man_mut(who) {
            m.yield_over = true;
        }
    }

    fn man_mut(&mut self, who: Who) -> Option<&mut Man> {
        match who {
            Who::Player(s) => self.players.get_mut(s).map(|p| &mut p.people),
            Who::Npc(i) => self.npcs.get_mut(i).map(|n| &mut n.people),
        }
    }

    /// Whether a pushed place is a step's reach from where the body stands and no nearer a wall than it was
    fn push_clear(&self, from: V3, to: V3) -> bool {
        let body = Player::new(from);
        let clearance = |pos: V3| self.world.wall_clearance(&Player { pos, ..body });
        let worst = clearance(from).min(0.0);
        let mid = [(from[0] + to[0]) / 2.0, from[1], (from[2] + to[2]) / 2.0];
        let ground = self.world.ground_at(to[0], to[2], from[1] + super::nav::STEP).is_some_and(|f| (f - from[1]).abs() <= super::nav::STEP);
        ground && clearance(to) >= worst && clearance(mid) >= worst
    }

    /// Player slot `slot`'s move from `before` among the other men (in place of `keep_out_of_bodies`). A man
    /// climbing (a ladder, a ledge: `pushed` false) lists the men his move ran into and is not pushed.
    pub(super) fn slot_pass(&mut self, slot: usize, before: V3, pushed: bool) {
        let Some((me, collides)) = self.people_body(Who::Player(slot)) else { return };
        // A man who did not move meets no one
        if still(before, me.feet) {
            return;
        }
        let to = me.feet;
        let swept = self.swept_rooms(Who::Player(slot), to);
        let others = self.people_others(Who::Player(slot), &swept);
        let list: Vec<Other> = others.iter().map(|o| o.1).collect();
        // A climber's contacts are the men his place cuts, with no push between them
        if !pushed {
            let met = people::contacts(to, me.radius, me.height, &list);
            self.players[slot].people.bumped = met.iter().map(|&k| others[k].0).collect();
            return;
        }
        let pass = people::pass_settled(before, to, me.radius, me.height, collides, &list, |at| {
            self.push_clear(to, at).then(|| [at[0], self.floor_after_push(at, to[1]), at[2]])
        });
        let p = &mut self.players[slot];
        p.people.bumped = pass.bumped.iter().map(|&k| others[k].0).collect();
        if pass.at != to {
            p.player.pos = pass.at;
        }
    }

    /// Makes what is solid that of character `i`'s own rooms, as its walk has it (`Sim::rooms_of_body`); gives back
    /// what was, for `Sim::leave_rooms`
    fn enter_npc_rooms(&mut self, i: usize) -> Option<Vec<crate::collision::SolidRoom>> {
        let feet = [self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]];
        let own = Sim::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, feet, &mut self.npcs[i].walk_rooms);
        Sim::enter_rooms(&mut self.world, &mut self.applied_rooms, own)
    }

    /// The characters' moves this tick (from `from`, their feet as the tick began) among the other men,
    /// in their order, in place of pushing them apart
    pub(super) fn npc_passes(&mut self, from: &[V3]) {
        for i in 0..self.npcs.len() {
            // His collision as last turned off or on takes effect at his own move
            self.people_apply_pending(Who::Npc(i));
            let Some((me, collides)) = self.people_body(Who::Npc(i)) else { continue };
            let start = from.get(i).copied().unwrap_or(me.feet);
            if still(start, me.feet) {
                continue;
            }
            let to = me.feet;
            let swept = self.swept_rooms(Who::Npc(i), to);
            let others = self.people_others(Who::Npc(i), &swept);
            let list: Vec<Other> = others.iter().map(|o| o.1).collect();
            // Its pushes meet the walls and floors of its own rooms, as its walk does
            let before = self.enter_npc_rooms(i);
            let pass = people::pass_settled(start, to, me.radius, me.height, collides, &list, |at| {
                self.push_clear(to, at).then(|| [at[0], self.floor_after_push(at, to[1]), at[2]])
            });
            Sim::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
            let n = &mut self.npcs[i];
            n.people.bumped = pass.bumped.iter().map(|&k| others[k].0).collect();
            if pass.at != to {
                n.pos = [pass.at[0], n.pos[1] + pass.at[1] - n.floor, pass.at[2]];
                n.floor = pass.at[1];
                // Its room moves on with it, as its walk's does
                if self.body_rooms {
                    Sim::advance_body(&self.visibility, &self.level, self.sht.as_ref(), &mut self.npcs[i].walk_rooms, to, pass.at);
                }
            }
        }
    }

    /// Where man `who` faces, across the floor
    pub(super) fn people_facing(&self, who: Who) -> [f32; 2] {
        let yaw = match who {
            Who::Player(s) => self.players[s].people.facing.unwrap_or_else(|| super::dequantize(self.players[s].look.0)),
            Who::Npc(i) => -self.npcs[i].yaw,
        }
        .to_radians();
        [-yaw.sin(), yaw.cos()]
    }

    /// Whether man `who` is played by the AI (a teammate, a terrorist, a hostage), not by a player
    fn ai_man(&self, who: Who) -> bool {
        match who {
            Who::Player(s) => self.players.get(s).is_some_and(|p| p.ai_played),
            Who::Npc(_) => true,
        }
    }

    /// The way man `who` steps aside this tick, from his own feet, and whether this step is his last (the man he
    /// steps aside for is far enough away: it ends after the step); `None` once the step aside is over
    fn yield_way_of(&self, who: Who) -> Option<([f32; 2], bool)> {
        let y = self.man(who).filter(|m| m.steps_aside())?.yielding?;
        let (me, _) = self.people_body(who)?;
        let (him, _) = self.people_body(y.for_whom)?;
        if self.time - y.since > people::YIELD_SECONDS {
            return None;
        }
        let last = y.over(self.time, me.feet, him.feet, super::sweep::RADIUS);
        let (dx, dz) = (him.feet[0] - me.feet[0], him.feet[2] - me.feet[2]);
        let l = (dx * dx + dz * dz).sqrt();
        let d = if l > 1e-4 { [dx / l, dz / l] } else { let f = self.people_facing(who); [-f[0], -f[1]] };
        let e = people::yield_way(d, self.people_facing(y.for_whom))?;
        // Not toward a drop: the top floor, a body's radius that way, of the rooms whose volumes hold that point (where
        // none does, no step)
        let probe = [me.feet[0] + e[0] * super::sweep::RADIUS, me.feet[1], me.feet[2] + e[1] * super::sweep::RADIUS];
        let rooms = self.visibility.rooms_in_volumes(&self.level, probe);
        let floor = people::top_floor_at(&rooms, |r| self.world.floors_in(r, probe[0], probe[2]))?;
        (me.feet[1] - floor < super::sweep::LEDGE).then_some((e, last))
    }

    /// A teammate the AI plays who is stepping aside: his input for this tick faces away from the way
    /// he steps and walks back along it (`input` otherwise)
    pub(super) fn yield_input(&mut self, slot: usize, input: Input) -> Input {
        let who = Who::Player(slot);
        if !self.ai_man(who) || !self.players[slot].people.steps_aside() {
            return input;
        }
        // On a ladder he climbs away from the man he steps aside for, facing as he faces: down from one
        // above him, up from one below; only its time ends it
        if self.players[slot].ladder.is_some() {
            let y = self.players[slot].people.yielding.expect("stepping aside");
            let him = self.people_body(y.for_whom).map(|(s, _)| s.feet);
            let Some(him) = him.filter(|_| self.time - y.since <= people::YIELD_SECONDS) else {
                self.end_yield(who);
                return input;
            };
            let down = him[1] > self.players[slot].player.pos[1];
            return Input { forward: !down, back: down, left: false, right: false, ..input };
        }
        let Some((e, last)) = self.yield_way_of(who) else {
            self.end_yield(who);
            return input;
        };
        if last {
            self.end_yield(who);
        }
        // Facing the point behind him (map-space forward is (-sin, cos) of the yaw), so the back key walks him along the way
        let yaw = super::quantize(e[0].atan2(-e[1]).to_degrees());
        Input { yaw, forward: false, back: true, left: false, right: false, ..input }
    }

    /// The characters stepping aside: each walks back along his way at the pace of a man walking back
    /// (from where the tick began, `from`), in place of his own move this tick
    pub(super) fn npc_yields(&mut self, from: &[V3], dt: f32) {
        for i in 0..self.npcs.len() {
            if !self.npcs[i].people.steps_aside() {
                continue;
            }
            // A man who has given up kneels where he is
            if self.npcs[i].surrendered() {
                self.end_yield(Who::Npc(i));
                continue;
            }
            // A hostage on his knees, or in any posture but standing, does not slide aside
            if self.is_hostage(i) && self.npcs[i].stance.is_some_and(|s| s != crate::mission::Stance::Stand) {
                self.end_yield(Who::Npc(i));
                continue;
            }
            // Its step meets the walls and floors of its own rooms, as its walk does
            let before = self.enter_npc_rooms(i);
            self.npc_yield_step(i, from, dt);
            Sim::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
        }
    }

    /// Character `i`'s step aside this tick (see `npc_yields`)
    fn npc_yield_step(&mut self, i: usize, from: &[V3], dt: f32) {
        let Some((e, last)) = self.yield_way_of(Who::Npc(i)) else {
            self.end_yield(Who::Npc(i));
            return;
        };
        let start = from.get(i).copied().unwrap_or([self.npcs[i].pos[0], self.npcs[i].floor, self.npcs[i].pos[2]]);
        let crouched = super::terrorist::kneels(self.npcs[i].stance);
        let step = super::movement::pace(super::movement::Movement::Back, crouched, 0, 0) * dt;
        let to = [start[0] + e[0] * step, start[1], start[2] + e[1] * step];
        let n_start = [start[0], start[1], start[2]];
        // A step he cannot take ends the step aside
        let floor = self.world.ground_at(to[0], to[2], start[1] + super::nav::STEP).filter(|f| (f - start[1]).abs() <= super::nav::STEP);
        let Some(floor) = floor.filter(|&f| self.push_clear(n_start, [to[0], f, to[2]])) else {
            self.end_yield(Who::Npc(i));
            return;
        };
        let n = &mut self.npcs[i];
        n.pos = [to[0], n.pos[1] + floor - n.floor, to[2]];
        n.floor = floor;
        // Facing the point behind him
        n.yaw = (-e[0]).atan2(-e[1]).to_degrees();
        n.walking = true;
        // This tick he runs only his step aside
        n.people.stepped = true;
        if last {
            n.people.yield_over = true;
        }
        // His room moves on with him, as his walk's does
        if self.body_rooms {
            Sim::advance_body(&self.visibility, &self.level, self.sht.as_ref(), &mut self.npcs[i].walk_rooms, n_start, [to[0], floor, to[2]]);
        }
    }

    /// One line of the event log for a yield or a collision-off
    fn log_people(&mut self, what: &'static str, who: Who, whom: Option<Who>) {
        let name = |w: Who| match w {
            Who::Player(s) => format!("p{s}"),
            Who::Npc(i) => format!("n{i}"),
        };
        let tick = (self.time / super::TICK).round() as u32;
        self.people_events.push(crate::telemetry::AiEvent::People { t: self.time, tick, what, who: name(who), whom: whom.map(name) });
    }

    /// Each man's seniority: the man the player plays first, then a Rainbow team's men by their place in
    /// it (set by the squad), and a terrorist's or a hostage's by his place in his team as the men were
    /// added, the dead and the surrendered still counted (a body laid out dead from the start has no team)
    fn people_ranks(&mut self) {
        for p in self.players.iter_mut().filter(|p| p.active && p.own && !p.ai_played) {
            p.people.rank = people::PLAYER_RANK;
        }
        let mut counts: std::collections::HashMap<Option<usize>, u32> = std::collections::HashMap::new();
        for n in self.npcs.iter_mut().filter(|n| n.mind.is_some() || !n.removed) {
            let team = n.mind.as_ref().map(|m| m.team);
            let k = counts.entry(team).or_insert(0);
            n.people.rank = people::TEAM_RANK_BASE + *k;
            *k += 1;
        }
    }

    /// The men's part after every move of the tick: ranks, who steps aside for whom, the stuck checks of
    /// the men the AI plays (`moved_keys`: the slots whose input meant to move), and collision coming back
    pub(super) fn people_tick(&mut self, moved_keys: &[usize], dt: f32) {
        let now = self.time;
        self.people_ranks();
        let men: Vec<Who> = (0..self.players.len()).map(Who::Player).chain((0..self.npcs.len()).map(Who::Npc)).filter(|&w| self.people_body(w).is_some()).collect();
        let on_ladder = |sim: &Sim, w: Who| matches!(w, Who::Player(s) if sim.players[s].ladder.is_some() || sim.players[s].people.on_ladder);
        // Each man in turn, as each brain thinks: his stuck check (a man the AI plays who meant to move the tick
        // before), then the men his own move ran into. A collision turned off takes effect at his next move, so a
        // later man's bump this tick still meets it on
        for &b in &men {
            if self.ai_man(b) {
                let meant_now = match b {
                    Who::Player(s) => moved_keys.contains(&s),
                    Who::Npc(i) => self.npcs[i].walking,
                };
                let Some((me, _)) = self.people_body(b) else { continue };
                let off = self.man_mut(b).is_some_and(|m| {
                    let meant = std::mem::replace(&mut m.meant_last, meant_now);
                    meant && m.stuck_step(me.feet, dt) && m.on_stuck(me.feet, now)
                });
                if off {
                    self.log_people("collision_off", b, None);
                }
            }
            // Who steps aside for him
            let Some(bm) = self.man(b).cloned() else { continue };
            let b_ladder = on_ladder(self, b);
            for &p in &bm.bumped {
                let Some(pm) = self.man(p) else { continue };
                if !self.ai_man(p) || pm.yielding.is_some() || self.people_body(p).is_none() {
                    continue;
                }
                let p_ladder = on_ladder(self, p);
                // A man who has given up is made to step aside for no one
                if matches!(p, Who::Npc(i) if self.npcs[i].surrendered()) {
                    continue;
                }
                let sits = matches!(p, Who::Npc(i) if matches!(self.npcs[i].stance, Some(crate::mission::Stance::SitInChair | crate::mission::Stance::Slouch)));
                // A hostage in any posture but standing is not made to step aside
                if matches!(p, Who::Npc(i) if self.is_hostage(i) && self.npcs[i].stance.is_some_and(|s| s != crate::mission::Stance::Stand)) {
                    continue;
                }
                if people::makes_yield(bm.rank, pm.rank, b_ladder, p_ladder, bm.collides && pm.collides, sits) {
                    if let Some(m) = self.man_mut(p) {
                        m.yielding = Some(people::Yield { for_whom: b, since: now });
                    }
                    self.log_people("yield", p, Some(b));
                }
            }
            // Last, his own step aside, if it ran out or was refused: the men after him in the tick find it gone
            if let Some(m) = self.man_mut(b).filter(|m| m.yield_over) {
                m.yielding = None;
                m.yield_over = false;
            }
        }
        // Collision comes back: at once for the man the player plays
        for &w in &men {
            let player_played = matches!(w, Who::Player(s) if !self.players[s].ai_played);
            let Some((me, _)) = self.people_body(w) else { continue };
            if let Some(m) = self.man_mut(w) {
                m.collision_step(me.feet, now, player_played);
                if player_played {
                    m.yielding = None;
                    m.yield_over = false;
                }
            }
        }
    }
}
