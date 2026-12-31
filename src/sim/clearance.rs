//! Living men and the walls round them: where a man's posed body and gun are, and whether a wall or a
//! shut leaf stands between a point of him and his own body.

use super::*;
use crate::collision;
use crate::mission::Stance;
use std::collections::BTreeMap;

/// A face steeper than this (the vertical part of its normal under it) is a wall, not a floor or a ceiling
const WALL_NORMAL_Y: f32 = 0.7;

/// How often a still man is looked at, in ticks (each on a tick of his own)
const LOOK_EVERY: usize = 15;
/// How far one tick takes a man stepping back: a slow step
const STEP: f32 = 1.0;
/// How far past clear a step goes
const SPARE: f32 = 2.0;
/// How far from where he first stood a man is ever stepped
const MOST: f32 = 40.0;
/// The most steps a man takes about one place
const TRIES: u8 = 3;
/// A floor this much higher or lower than where he first stood is another floor, not stepped to
const LEDGE: f32 = 10.0;
/// The most men a tick looks for a place for, in turn
const LOOKS: usize = 2;

#[cfg(test)]
thread_local! {
    /// How often a man was posed and skinned for a bullet or for this module's questions
    pub(super) static POSES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// What is kept of a man standing still
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stood {
    /// Where he first stood
    anchor: V3,
    /// What is left of the step he is taking
    go: [f32; 2],
    steps: u8,
    /// The tick a place was last looked for
    looked: Option<usize>,
}

/// What a teammate's squad says of him this tick
#[derive(Clone, Debug, Default)]
pub(crate) struct Told {
    /// The places he counts as at, and how near counts, each by the check that uses it
    pub places: Vec<(V3, f32)>,
    /// He has a man to shoot at
    pub aims: bool,
}

/// What the sim keeps for the step back
#[derive(Default)]
pub(crate) struct Kept {
    /// The men standing still
    men: BTreeMap<(bool, usize), Stood>,
    /// The next man to look for a place for
    next: usize,
    /// For each teammate, what his team says of him
    pub(crate) sent: BTreeMap<usize, Told>,
    /// How far each man reaches across the floor from his feet, and how high, as last posed
    size: BTreeMap<(bool, usize), (f32, f32)>,
    /// Shots whose nearest point of a man was past a wall from him, for the clipping report
    pub(crate) refused: std::cell::Cell<u32>,
}

fn key(who: Actor) -> (bool, usize) {
    match who {
        Actor::Npc(i) => (true, i),
        Actor::Player(s) => (false, s),
    }
}

fn flat(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// A point of a man past a wall or a leaf from his own body
#[derive(Clone, Copy)]
pub(crate) struct Past {
    /// How far past it, along the line from the nearest of his body that does not see it
    depth: f32,
    /// A door's leaf rather than a wall
    leaf: bool,
    /// The step across the floor that brings the point back to the face
    away: [f32; 2],
}

/// A living man as he is posed at this tick, in world space
pub(crate) struct Living {
    pub who: Actor,
    pub feet: V3,
    pub pelvis: V3,
    pub chest: V3,
    /// His body as chains from the hips (`Body`)
    pub chain: Body,
    /// The model's points
    pub points: Vec<V3>,
    pub muzzle: Option<V3>,
    pub stance: &'static str,
    pub motion: String,
    pub walking: bool,
}

/// A man's body as chains from the hips, each joint from the one before it, by the model's bones: hips,
/// chest, neck, head; and each leg's hips, hip joint, knee, foot (a model with none of one repeats the
/// one before)
pub(crate) type Body = [[V3; 4]; 3];

/// The body of a man posed as `bones`, standing as `place` has him with his feet at `feet`
pub(crate) fn body_of(skeleton: &crate::skeleton::Skeleton, bones: &[crate::skeleton::Transform], place: &combat::Placement, feet: V3) -> Body {
    let bone = |name: &str| bones.get(skeleton.bones.iter().position(|b| b.name == name)?).map(|b| place.to_world(b.pos));
    let hips = bone("Hips").or_else(|| bone("Pelvis")).unwrap_or([feet[0], feet[1] + 90.0 * place.scale[1], feet[2]]);
    let chest = bone("Chest").unwrap_or(hips);
    let neck = bone("Neck").unwrap_or(chest);
    let leg = |side: &str| {
        let hip = bone(&format!("{side}UpLeg")).unwrap_or(hips);
        let knee = bone(&format!("{side}LowLeg")).unwrap_or(hip);
        [hips, hip, knee, bone(&format!("{side}Foot")).unwrap_or(knee)]
    };
    [[hips, chest, neck, bone("Head").unwrap_or(neck)], leg("Left"), leg("Right")]
}

impl Sim {
    /// The living man `who` as he is posed now; none when he is not one, or there is no model to pose
    pub(crate) fn living(&self, who: Actor) -> Option<Living> {
        self.living_back(who, 0.0)
    }

    /// `living`, a player's body as a shooter saw it `back` ticks ago (see `seen_then`)
    fn living_back(&self, who: Actor, back: f32) -> Option<Living> {
        let chars = self.characters.as_ref()?;
        #[cfg(test)]
        POSES.with(|n| n.set(n.get() + 1));
        let (place, skeleton, bones, skin, weapon, stance, motion, walking, feet) = match who {
            Actor::Npc(i) => {
                let n = self.npcs.get(i).filter(|n| !n.health.is_dead() && n.in_play() && !n.seated)?;
                let rig = chars.body(n).1?;
                let bones = chars.bones(n, self.time, self.fall_clock(), characters::Characters::idle_frame(n, self.time))?;
                let stance = match n.stance {
                    Some(s) if terrorist::kneels(Some(s)) => "kneel",
                    _ => "stand",
                };
                let motion = chars.motion_label(n, self.time);
                (chars.placement(n), &rig.skeleton, bones, &rig.skin, n.weapon.and_then(|w| Some(&chars.weapons.get(w)?.1)), stance, motion, n.walking, [n.pos[0], n.floor, n.pos[2]])
            }
            Actor::Player(s) => {
                let p = self.players.get(s).filter(|p| p.active && p.respawn_at.is_none())?;
                let rig = chars.rig.as_ref()?;
                let seen = self.seen_then(s, back)?;
                let bones = self.posed_bones(&seen)?;
                let place = combat::Placement { pos: seen.feet, yaw_deg: -seen.yaw, scale: [1.0; 3] };
                let walking = !matches!(seen.movement, movement::Movement::Idle | movement::Movement::Fire);
                let motion = format!("{:?}{}{}{}", seen.movement, if seen.peek.is_some() { " peek" } else { "" }, if seen.reloading.is_some() { " reload" } else { "" }, if seen.firing { " firing" } else { "" });
                (place, &rig.skeleton, bones, &rig.skin, p.arms.weapon(), if seen.crouched { "crouch" } else { "stand" }, motion, walking, seen.feet)
            }
        };
        let chain = body_of(skeleton, &bones, &place, feet);
        let bone = |name: &str| bones.get(skeleton.bones.iter().position(|b| b.name == name)?).copied();
        let muzzle = weapon.zip(bone("RightHand")).map(|(w, hand)| {
            let at = crate::motion::quat_rotate(hand.rot, w.muzzle);
            place.to_world([0, 1, 2].map(|k| hand.pos[k] + at[k]))
        });
        let points = skin.apply(&bones).into_iter().map(|v| place.to_world(v)).collect();
        Some(Living { who, feet, pelvis: chain[0][0], chest: chain[0][1], chain, points, muzzle, stance, motion, walking })
    }

    /// Every living man there may be
    pub(crate) fn living_actors(&self) -> impl Iterator<Item = Actor> + use<> {
        (0..self.players.len()).map(Actor::Player).chain((0..self.npcs.len()).map(Actor::Npc))
    }

    /// How far along the line from `from` to `to` the first wall or door leaf stands, a leaf only
    /// when `leaf` says so of its door; none when nothing does. Floors and ceilings are not walls,
    /// and what bullets pass (glass, a chain fence, leaf cards) stands in nobody's way. A leaf a
    /// round has just gone through stands there still.
    fn wall_between(&self, rooms: &[u32], from: V3, to: V3, leaf: &dyn Fn(usize) -> bool) -> Option<(f32, collision::RayHit)> {
        let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len < 1.0 {
            return None;
        }
        let dir = d.map(|v| v / len);
        let mut gone = 0.0;
        // Past what does not count (a floor, a leaf standing open) and on
        for _ in 0..4 {
            let start = [0, 1, 2].map(|k| from[k] + dir[k] * gone);
            let h = self.world.barrier_hit_in(start, dir, len - gone, rooms)?;
            let counts = match h.door {
                Some(i) => leaf(i),
                None => h.normal[1].abs() < WALL_NORMAL_Y,
            };
            if counts {
                return Some((gone + h.dist, h));
            }
            gone += h.dist + 0.5;
            if gone >= len {
                break;
            }
        }
        None
    }

    /// How far `point`, part of a man whose body is `body` and whose feet are at `feet`, is past a
    /// wall or a leaf from that body: none when any of the body sees it. The body is a chain from
    /// the hips up, each counted while the one below has a clear way to it, so that a head leant
    /// round a corner is seen by the neck.
    pub(crate) fn past_wall(&self, feet: V3, body: &Body, point: V3) -> Option<Past> {
        let len = |a: V3, b: V3| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        let any = |_: usize| true;
        let mut rooms = self.line_rooms(feet, None);
        let mut nearest: Option<(f32, V3, collision::RayHit)> = None;
        for (c, chain) in body.iter().enumerate() {
            for (n, &from) in chain.iter().enumerate() {
                // The hips are every chain's start, looked from once; a joint the model has not adds nothing
                if n > 0 {
                    if from == chain[n - 1] {
                        continue;
                    }
                    rooms.extend(self.rooms_crossing(chain[n - 1], from));
                    if self.wall_between(&rooms, chain[n - 1], from, &any).is_some() {
                        break;
                    }
                } else if c > 0 {
                    continue;
                }
                rooms.extend(self.rooms_crossing(from, point));
                let (at, hit) = self.wall_between(&rooms, from, point, &any)?;
                let depth = len(from, point) - at;
                if nearest.as_ref().is_none_or(|n| depth < n.0) {
                    nearest = Some((depth, from, hit));
                }
            }
        }
        let (depth, from, hit) = nearest?;
        // Back out of the face, by as far as the point is past it square on
        let flat = hit.normal[0].hypot(hit.normal[2]);
        let away = if flat > 0.0 {
            let n = [hit.normal[0] / flat, hit.normal[2] / flat];
            let square = depth * ((point[0] - from[0]) * n[0] + (point[2] - from[2]) * n[1]).abs() / len(from, point);
            n.map(|v| v * square)
        } else {
            [0.0; 2]
        };
        Some(Past { depth, leaf: hit.door.is_some(), away })
    }

    /// Whether a shot may strike `point` of a man: nothing stands between it and his body. `first`
    /// is the shot's nearest point of him, whose refusal is counted
    pub(crate) fn counts_point(&self, feet: V3, body: &Body, point: V3, first: &mut bool) -> bool {
        let counts = self.past_wall(feet, body, point).is_none();
        if std::mem::take(first) && !counts {
            self.stood.refused.set(self.stood.refused.get() + 1);
        }
        counts
    }

    /// Whether a wall or a leaf stands between `point`, on the living man `who` as he is posed now,
    /// and his own body
    pub(crate) fn cut_off(&self, who: Actor, point: V3) -> bool {
        self.living(who).is_some_and(|m| self.past_wall(m.feet, &m.chain, point).is_some())
    }

    /// Steps the men who stand, kneel or lie still with a part of them or their gun through a wall or
    /// a leaf standing back out of it, a little each tick (`body_clearance`): every one the game moves
    /// itself, never a man a human plays
    pub(crate) fn stand_clear(&mut self) {
        if !self.body_clearance || self.characters.is_none() {
            return;
        }
        let tick = (self.time / TICK).round() as usize;
        let all: Vec<Actor> = self.living_actors().collect();
        for &who in &all {
            let Some((feet, still)) = self.standing_at(who) else {
                self.stood.men.remove(&key(who));
                continue;
            };
            let fresh = Stood { anchor: feet, go: [0.0; 2], steps: 0, looked: None };
            let mut s = self.stood.men.get(&key(who)).copied().unwrap_or(fresh);
            // Farther than he may be stepped from where he stood: that was another place, and is forgotten
            if flat(feet, s.anchor) > MOST {
                s = fresh;
            }
            if !still {
                s.go = [0.0; 2];
            } else if s.go != [0.0; 2] {
                let len = s.go[0].hypot(s.go[1]);
                let part = (STEP / len).min(1.0);
                let by = s.go.map(|g| g * part);
                // The place is looked at again for every part of the step: men, leaves and floor move
                let to = [feet[0] + by[0], feet[2] + by[1]];
                if self.place_will_do(who, feet, to, s.anchor).and_then(|()| self.sight_kept(who, feet, to)).is_ok() && self.stand_at(who, to) {
                    s.go = [s.go[0] - by[0], s.go[1] - by[1]];
                    if s.go[0].hypot(s.go[1]) < 0.01 {
                        s.go = [0.0; 2];
                    }
                } else {
                    s.go = [0.0; 2];
                }
            }
            self.stood.men.insert(key(who), s);
        }
        // A few look for a place each tick, in turn
        let (from, mut looks) = (self.stood.next, 0);
        for k in 0..all.len() {
            if looks == LOOKS {
                break;
            }
            let n = (from + k) % all.len();
            let who = all[n];
            let Some(mut s) = self.stood.men.get(&key(who)).copied() else { continue };
            if s.go != [0.0; 2] || s.steps >= TRIES || s.looked.is_some_and(|t| tick.saturating_sub(t) < LOOK_EVERY) || !self.standing_at(who).is_some_and(|(_, still)| still) {
                continue;
            }
            looks += 1;
            self.stood.next = n + 1;
            s.looked = Some(tick);
            if let Ok(go) = self.way_clear(who, s.anchor) {
                (s.go, s.steps) = (go, s.steps + 1);
            }
            self.stood.men.insert(key(who), s);
        }
    }

    /// Where a man the game moves stands, and whether he may be stepped from there; none for anyone
    /// else: the dead, one in a seat, on a ladder or climbing, one a human plays
    pub(super) fn standing_at(&self, who: Actor) -> Option<(V3, bool)> {
        match who {
            Actor::Npc(i) => {
                let n = self.npcs.get(i).filter(|n| !n.health.is_dead() && n.in_play() && !n.seated && n.ladder.is_none())?;
                Some(([n.pos[0], n.floor, n.pos[2]], self.npc_plain(i)))
            }
            Actor::Player(s) => {
                let p = self.players.get(s).filter(|p| p.active && p.respawn_at.is_none() && p.ai_played && p.climbing.is_none() && p.ladder.is_none())?;
                Some((p.player.pos, self.operative_plain(s)))
            }
        }
    }

    /// Whether a character stands or kneels with nothing under way: no walk, work, throw, reload,
    /// gesture or escort, awake and unhurt, with nobody to shoot at and not firing. A terrorist's gun stays up long
    /// after a noise, so the man he is after is what counts; one with no mind goes by his gun
    fn npc_plain(&self, i: usize) -> bool {
        let (n, now) = (&self.npcs[i], self.time);
        let fired = n.last_shot > 0.0 && now - n.last_shot <= TICK + TICK / 2.0;
        matches!(n.health.state, combat::NpcState::Idle)
            && matches!(n.stance, None | Some(Stance::Stand) | Some(Stance::Kneel))
            && !n.walking && !n.mind.as_ref().map_or(n.aiming, |m| m.target.is_some()) && !fired && n.reload.is_none() && n.stunned_until <= now && n.dazed_until <= now && !self.gesturing(i, now)
            && n.mind.as_ref().is_none_or(|m| {
                !m.surrendered() && !m.throwing() && m.following.is_none() && m.more.escort.is_none() && m.more.answers.is_empty()
                    && m.doing.is_none() && m.lock_pick.is_none() && m.reload_until.is_none() && m.stunned_for(now).is_none()
                    && m.path.is_empty() && m.panic.is_none() && m.cover_run.as_ref().is_none_or(|r| r.there.is_some())
                    && matches!(m.spent, None | Some(terrorist::Spent::Holding))
            })
    }

    /// The same of an operative the game plays: nothing in his hands but his gun, at rest
    fn operative_plain(&self, s: usize) -> bool {
        let (p, now) = (&self.players[s], self.time);
        p.moved_speed == 0.0 && p.player.on_ground && p.drop_fall.is_none()
            && p.reload_until.is_none() && p.stunned_until <= now && p.dazed_until <= now
            && p.throw.is_none() && p.charge_from.is_none() && !p.equipped_grenade && !p.use_holding && !p.was_use && self.gadgets.hold_of(s).is_none()
            && !p.gun_trigger && p.flash_until <= now && !self.stood.sent.get(&s).is_some_and(|t| t.aims)
            && !self.seen_then(s, 0.0).is_some_and(|seen| seen.flinch.is_some())
    }

    /// The step, across the floor, that takes a still man out of the wall he pokes through, or why there
    /// is none: he pokes through nothing, or the place it takes him to will not do
    fn way_clear(&mut self, who: Actor, anchor: V3) -> Result<[f32; 2], &'static str> {
        let m = self.living(who).ok_or("no body")?;
        let size = m.points.iter().fold((0.0f32, 0.0f32), |(r, t), p| (r.max(flat(*p, m.feet)), t.max(p[1] - m.feet[1])));
        self.stood.size.insert(key(who), size);
        let rel: Vec<V3> = m.points.iter().chain(&m.muzzle).map(|p| [p[0] - m.feet[0], p[1] - m.feet[1], p[2] - m.feet[2]]).collect();
        let mut worst: Option<Past> = None;
        for p in characters::farthest_by_bearing(&rel, [1.0; 3]) {
            let point = [m.feet[0] + p[0], m.feet[1] + p[1], m.feet[2] + p[2]];
            if let Some(past) = self.past_wall(m.feet, &m.chain, point) {
                if past.depth > worst.map_or(COUNTS_OVER, |w| w.depth) {
                    worst = Some(past);
                }
            }
        }
        let away = worst.ok_or("clear by the far points")?.away;
        let len = away[0].hypot(away[1]);
        if len < 0.01 {
            return Err("no way out of the face");
        }
        let go = away.map(|a| a / len * (len + SPARE));
        // Never farther than he may go from where he first stood: part of the way is better than none
        for share in [1.0, 0.5, 0.25] {
            let go = go.map(|g| g * share);
            let to = [m.feet[0] + go[0], m.feet[2] + go[1]];
            if let Err(why) = self.place_will_do(who, m.feet, to, anchor).and_then(|()| self.sight_kept(who, m.feet, to)) {
                if share == 0.25 {
                    return Err(why);
                }
            } else {
                return Ok(go);
            }
        }
        Err("no place")
    }

    /// The places a man counts as at, how near counts, and whether that is measured up and down too:
    /// each by the check that uses it
    fn spots_of(&self, who: Actor) -> Vec<(V3, f32, bool)> {
        match who {
            Actor::Player(s) => self.stood.sent.get(&s).map_or_else(Vec::new, |t| t.places.iter().map(|&(at, near)| (at, near, false)).collect()),
            Actor::Npc(i) => {
                let Some(m) = self.npcs.get(i).and_then(|n| n.mind.as_ref()) else { return Vec::new() };
                let cover = m.running().map(|r| (r.to, original_ai::COVER_ARRIVE, true));
                cover.into_iter().chain(m.post().map(|p| (p.spot, squad::team::SNIPE_PLACED, false))).collect()
            }
        }
    }

    /// Whether door `i`'s leaf could touch a man of this size at `at`, or along his way there from
    /// `feet`: within his reach, and nearer than he was; a leaf that moves, anywhere it will come to
    fn leaf_in_way(&self, i: usize, feet: V3, new: V3, (reach, tall): (f32, f32)) -> bool {
        let d = &self.door_states[i];
        if d.gone {
            return false;
        }
        let target = d.aim.unwrap_or(if d.opening { 1.0 } else { 0.0 });
        let moving = d.open != target && !d.blocked;
        let gap = |at: V3| self.world.leaf_gap(i, at, tall, moving.then_some((d.open, target)));
        let is = gap(new);
        is < reach && (moving || is < gap(feet))
    }

    /// Whether a man may step from `feet` to `to`: near where he first stood (so that a post, a
    /// doorway stack and a firing line are kept), still there by the measure of the place he was
    /// sent to, on the same floor, clear of the walls, the leaves and other men
    pub(super) fn place_will_do(&self, who: Actor, feet: V3, to: [f32; 2], anchor: V3) -> Result<(), &'static str> {
        if (to[0] - anchor[0]).hypot(to[1] - anchor[2]) > MOST {
            return Err("too far from his place");
        }
        let floor = self.world.ground_at(to[0], to[1], feet[1] + LEDGE).filter(|f| (f - anchor[1]).abs() <= LEDGE).ok_or("a ledge")?;
        let new = [to[0], floor, to[1]];
        for (at, near, high) in self.spots_of(who) {
            // Never off the place he was sent to, which would walk him back
            let from = |p: V3| if high { dist3(p, at) } else { flat(p, at) };
            let (was, is) = (from(feet), from(new));
            if is > near && is > was {
                return Err("off the place he was sent to");
            }
        }
        // Nor where a leaf could touch any of him
        let size = self.stood.size.get(&key(who)).copied().unwrap_or((characters::FALL_RADIUS, self.world.params().eye_height));
        if (0..self.door_states.len()).any(|i| self.leaf_in_way(i, feet, new, size)) {
            return Err("near a leaf");
        }
        // Not nearer a wall than he may stand, unless nearer it already
        let clear = self.world.wall_clearance(&collision::Player::new(new));
        if clear < 0.0f32.min(self.world.wall_clearance(&collision::Player::new(feet))) {
            return Err("into a wall");
        }
        let eye = self.world.params().eye_height;
        for o in self.living_actors().filter(|&o| o != who) {
            let Some(at) = self.where_is(o) else { continue };
            let (was, is) = (flat(feet, at), flat(new, at));
            // Never into another man
            if is < was && is < 2.0 * characters::FALL_RADIUS && (at[1] - floor).abs() < eye {
                return Err("into a man");
            }
        }
        Ok(())
    }

    /// Where a living man's feet are
    fn where_is(&self, who: Actor) -> Option<V3> {
        match who {
            Actor::Npc(i) => self.npcs.get(i).filter(|n| !n.health.is_dead() && n.in_play()).map(|n| [n.pos[0], n.floor, n.pos[2]]),
            Actor::Player(s) => self.players.get(s).filter(|p| p.active && p.respawn_at.is_none()).map(|p| p.player.pos),
        }
    }

    /// A man's eyes, a lean and all
    pub(super) fn eyes_of(&self, who: Actor) -> V3 {
        match who {
            Actor::Npc(i) => self.npc_eye(&self.npcs[i]),
            Actor::Player(s) => self.eye(s),
        }
    }

    /// How far a man's own sight reaches: a terrorist's the mission's whole distance, an operative's
    /// as his team looks
    fn own_sight_far(&self, who: Actor) -> f32 {
        match who {
            Actor::Npc(i) => self.npcs[i].mind.as_ref().map_or(squad::SIGHT, |m| terrorist::view_of(crate::mission::Alertness::Alert, m.sight).1),
            Actor::Player(_) => squad::sight_cap(self),
        }
    }

    /// Whether, stepped from `feet` to `to`, his eyes see the men of the other side that they see now,
    /// and no others: his cover and his angle stay as they are
    pub(super) fn sight_kept(&self, who: Actor, feet: V3, to: [f32; 2]) -> Result<(), &'static str> {
        let terrorist = |a: Actor| matches!(a, Actor::Npc(i) if self.npcs[i].mind.is_some());
        let other = |a: Actor| match (who, a) {
            (Actor::Player(s), Actor::Player(t)) => self.pvp && self.players[s].side != self.players[t].side,
            _ => terrorist(who) != terrorist(a),
        };
        let from = self.eyes_of(who);
        let new = [from[0] + to[0] - feet[0], from[1], from[2] + to[1] - feet[2]];
        let reach = self.own_sight_far(who);
        for o in self.living_actors().filter(|&o| o != who && other(o)) {
            if self.where_is(o).is_none_or(|at| flat(at, feet) > reach) {
                continue;
            }
            let target = self.eyes_of(o);
            if self.sees(from, target) != self.sees(new, target) {
                return Err("changes who he sees");
            }
        }
        Ok(())
    }

    pub(super) fn sees(&self, from: V3, to: V3) -> bool {
        let rooms = self.rooms_crossing(from, to);
        self.wall_between(&rooms, from, to, &|i| self.door_states[i].open < 1.0).is_none()
    }

    /// Stands the man at `to` across the floor, when there is floor there for him
    fn stand_at(&mut self, who: Actor, to: [f32; 2]) -> bool {
        let Some((feet, _)) = self.standing_at(who) else { return false };
        let Some(floor) = self.world.ground_at(to[0], to[1], feet[1] + LEDGE).filter(|f| (f - feet[1]).abs() <= LEDGE) else { return false };
        match who {
            Actor::Npc(i) => {
                let n = &mut self.npcs[i];
                n.pos = [to[0], n.pos[1] + floor - n.floor, to[1]];
                n.floor = floor;
            }
            Actor::Player(s) => self.players[s].player.pos = [to[0], floor, to[1]],
        }
        true
    }

    /// The squads' word on a teammate
    pub(crate) fn sent_to(&mut self, slot: usize, told: Told) {
        self.stood.sent.insert(slot, told);
    }

    /// Notes a hit at `point` on `who` for the clipping report, when one is being made
    pub(crate) fn probe_hit(&mut self, who: Actor, point: V3) {
        if self.clip_hits.is_some() {
            let past = self.cut_off(who, point);
            if let Some(hits) = self.clip_hits.as_mut() {
                hits.push(past);
            }
        }
    }
}

/// A depth over this counts
const COUNTS_OVER: f32 = 5.0;
/// How far round a man's upright axis through his chest another's points are inside him
const TRUNK: f32 = 20.0;

/// How often one kind of clipping was seen, and how deep
#[derive(Clone, Copy, Default, Debug)]
pub struct Seenings {
    pub times: u32,
    pub depth: f32,
    pub deepest: f32,
}

impl Seenings {
    fn add(&mut self, depth: f32) {
        self.times += 1;
        self.depth += depth;
        self.deepest = self.deepest.max(depth);
    }

    pub fn join(&mut self, o: Seenings) {
        self.times += o.times;
        self.depth += o.depth;
        self.deepest = self.deepest.max(o.deepest);
    }
}

/// A developer's count of how far living men are in walls, shut leaves and one another, sampled
/// while a game is played. Nothing in the game makes one.
#[derive(Clone, Default, Debug)]
pub struct Clipping {
    /// Men looked at, over all samples
    pub men: u32,
    /// Shots whose nearest point of a man was refused him
    pub refused: u32,
    /// The same by side
    pub sides: std::collections::BTreeMap<&'static str, u32>,
    /// By side and what he is in
    pub causes: std::collections::BTreeMap<(&'static str, &'static str), Seenings>,
    /// In a wall or leaf, by stance, motion and whether walking
    pub motions: std::collections::BTreeMap<String, Seenings>,
    /// Men looked at, by the same
    pub motion_men: std::collections::BTreeMap<String, u32>,
    pub hits: u32,
    pub hits_past: u32,
    /// With the rule on, why each man seen in a wall was still there
    pub why: std::collections::BTreeMap<String, u32>,
    /// The deepest in a wall or leaf: depth, time, feet, whom
    pub worst: Option<(f32, f32, V3, String)>,
}

impl Clipping {
    pub fn sample(&mut self, sim: &mut Sim) {
        self.refused += sim.stood.refused.take();
        for past in sim.clip_hits.get_or_insert_with(Vec::new).drain(..) {
            self.hits += 1;
            self.hits_past += past as u32;
        }
        let men: Vec<Living> = sim.living_actors().filter_map(|a| sim.living(a)).collect();
        for (k, m) in men.iter().enumerate() {
            self.men += 1;
            let side = match m.who {
                Actor::Player(_) => "operative",
                Actor::Npc(i) if sim.npcs[i].mind.is_some() => "terrorist",
                Actor::Npc(_) => "hostage",
            };
            *self.sides.entry(side).or_default() += 1;
            let key_name = format!("{} {}{}", m.stance, m.motion, if m.walking { " (walks)" } else { "" });
            *self.motion_men.entry(key_name.clone()).or_default() += 1;
            // Body and gun, wall and leaf
            let mut deep = [[0.0f32; 2]; 2];
            let mut sticks = (0.0f32, [0.0f32; 2]);
            for (gun, p) in m.points.iter().map(|p| (0, *p)).chain(m.muzzle.map(|p| (1, p))) {
                if let Some((depth, leaf)) = sim.past_wall(m.feet, &m.chain, p).map(|p| (p.depth, p.leaf)) {
                    deep[gun][leaf as usize] = deep[gun][leaf as usize].max(depth);
                    if depth > sticks.0 {
                        sticks = (depth, [p[0] - m.feet[0], p[2] - m.feet[2]]);
                    }
                }
            }
            let names = [["body in wall", "body in leaf"], ["gun in wall", "gun in leaf"]];
            for gun in 0..2 {
                for leaf in 0..2 {
                    if deep[gun][leaf] > COUNTS_OVER {
                        self.causes.entry((side, names[gun][leaf])).or_default().add(deep[gun][leaf]);
                    }
                }
            }
            let most = deep.iter().flatten().fold(0.0f32, |a, &b| a.max(b));
            if most > COUNTS_OVER {
                self.motions.entry(key_name.clone()).or_default().add(most);
                if sim.body_clearance {
                    let why = match sim.standing_at(m.who) {
                        None => "not the game's to move",
                        Some((_, false)) => "walking or hit",
                        Some(_) => match sim.stood.men.get(&key(m.who)).copied() {
                            Some(s) if s.go != [0.0; 2] => "stepping",
                            Some(s) if s.steps >= TRIES => "tries spent",
                            s => sim.way_clear(m.who, s.map_or(m.feet, |s| s.anchor)).err().unwrap_or("to be looked at"),
                        },
                    };
                    *self.why.entry(format!("{side}: {why}")).or_default() += 1;
                }
                if self.worst.as_ref().is_none_or(|w| most > w.0) {
                    self.worst = Some((most, sim.time, m.feet, format!("{:?} {side} {key_name}, sticking out by [{:.0}, {:.0}]", m.who, sticks.1[0], sticks.1[1])));
                }
            }
            let mut in_man = 0.0f32;
            for (j, o) in men.iter().enumerate() {
                if j == k || (o.feet[0] - m.feet[0]).hypot(o.feet[2] - m.feet[2]) > 150.0 {
                    continue;
                }
                let top = o.points.iter().fold(o.feet[1], |a, p| a.max(p[1]));
                for p in m.points.iter().chain(&m.muzzle) {
                    if p[1] >= o.feet[1] && p[1] <= top {
                        in_man = in_man.max(TRUNK - (p[0] - o.chest[0]).hypot(p[2] - o.chest[2]));
                    }
                }
            }
            if in_man > COUNTS_OVER {
                self.causes.entry((side, "in another man")).or_default().add(in_man);
            }
        }
    }

    pub fn join(&mut self, o: Clipping) {
        self.men += o.men;
        self.refused += o.refused;
        for (k, v) in o.sides {
            *self.sides.entry(k).or_default() += v;
        }
        self.hits += o.hits;
        self.hits_past += o.hits_past;
        for (k, v) in o.causes {
            self.causes.entry(k).or_default().join(v);
        }
        for (k, v) in o.motions {
            self.motions.entry(k).or_default().join(v);
        }
        for (k, v) in o.why {
            *self.why.entry(k).or_default() += v;
        }
        for (k, v) in o.motion_men {
            *self.motion_men.entry(k).or_default() += v;
        }
        if o.worst.as_ref().is_some_and(|w| self.worst.as_ref().is_none_or(|s| w.0 > s.0)) {
            self.worst = o.worst;
        }
    }

    pub fn report(&self) -> String {
        let pct = |n: u32, of: u32| 100.0 * n as f32 / of.max(1) as f32;
        let mut out = format!("men sampled {}, hits {}, past a wall or shut leaf {} ({:.1}%), shots refused a part of a man {}\n", self.men, self.hits, self.hits_past, pct(self.hits_past, self.hits), self.refused);
        for (side, n) in &self.sides {
            out += &format!("{side:<9} samples {n}\n");
        }
        for ((side, what), s) in &self.causes {
            out += &format!("{side:<9} {what:<14} {:>6} ({:.2}%) mean {:.0} max {:.0}\n", s.times, pct(s.times, self.sides.get(side).copied().unwrap_or(0)), s.depth / s.times.max(1) as f32, s.deepest);
        }
        for (why, n) in &self.why {
            out += &format!("still in a wall, {why}: {n}\n");
        }
        let mut worst: Vec<_> = self.motions.iter().collect();
        worst.sort_by_key(|m| std::cmp::Reverse(m.1.times));
        out += "motions in a wall or leaf, most often first\n";
        for (name, s) in worst.iter().take(12) {
            let of = self.motion_men.get(*name).copied().unwrap_or(0);
            out += &format!("  {name}: {} of {of} ({:.1}%) mean {:.0} max {:.0}\n", s.times, pct(s.times, of), s.depth / s.times.max(1) as f32, s.deepest);
        }
        if let Some((depth, time, at, who)) = &self.worst {
            out += &format!("worst {depth:.0} at {time:.1} s, feet [{:.0}, {:.0}, {:.0}], {who}\n", at[0], at[1], at[2]);
        }
        out
    }
}
