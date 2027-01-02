//! A dead player watching a living one in a round (see docs/multiplayer.md, "Watching"): their
//! own side's, through their eyes or from behind, and no free camera, so the dead cannot scout.
//! Only what the client already has is used: its copy of the game and the view it draws.

use crate::net::client::{Frame, Seen};
use crate::net::round::{Phase, RoundState};
use crate::sim::{Input, Sim};

type V3 = [f32; 3];

/// Delay in seconds after death before watching starts. The death camera shows the fall and turns
/// toward the killer first.
pub const DEATH_VIEW: f32 = 2.0;

/// Seconds to hold the view after the target's death appears in the displayed frame. Gives the
/// watcher time to see the death before switching targets.
pub const TARGET_GONE: f32 = 1.5;

/// How far back and how far up the camera behind a player goes
pub const BEHIND: f32 = 220.0;
pub const RISE: f32 = 40.0;

/// Distance to stop short of a camera-ray hit. Exceeds the maximum near-plane distance of 4 units.
const CLEARANCE: f32 = 12.0;

/// Offset of the four additional camera rays: right, left, up and down. These approximate a camera
/// with some volume.
const SPREAD: f32 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WatchMode {
    #[default]
    Eyes,
    Behind,
}

/// State used each frame to choose whom to watch and position the camera.
pub struct WatchContext<'a> {
    /// The client's copy of the game: sides, joins, who is alive as of the newest snapshot
    pub sim: &'a Sim,
    /// What the screen shows: where the others are, how they stand, who is shown dead
    pub frame: &'a Frame,
    pub me: usize,
    pub round: RoundState,
    /// The setup has bases for both sides
    pub team_game: bool,
    pub connected: bool,
    /// He is down with no man left to go on as, which is watched outside rounds too
    pub left_out: bool,
}

impl WatchContext<'_> {
    fn seen(&self, slot: usize) -> Option<&Seen> {
        self.frame.players.iter().find(|s| s.slot == slot)
    }

    /// Whether `slot` may be watched now: someone else, alive on screen and in the newest
    /// snapshot, and on the watcher's side in a team game (with no sides, anyone)
    fn eligible(&self, slot: usize) -> bool {
        let (Some(p), Some(s)) = (self.sim.players.get(slot), self.seen(slot)) else { return false };
        slot != self.me && p.active && p.respawn_at.is_none() && s.dead.is_none() && s.joined == p.joined && self.on_side(slot)
    }

    /// On the watcher's side in a team game; with no sides, anyone
    fn on_side(&self, slot: usize) -> bool {
        if !self.team_game {
            return true;
        }
        let mine = self.sim.players.get(self.me).and_then(|m| m.side);
        mine.is_some() && self.sim.players.get(slot).and_then(|p| p.side) == mine
    }

    fn candidates(&self) -> Vec<usize> {
        let mut slots: Vec<usize> = self.frame.players.iter().map(|s| s.slot).filter(|&s| self.eligible(s)).collect();
        slots.sort();
        slots
    }
}

/// Camera position in MAP space. Yaw and pitch use the same degree convention as `Input::look`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub eye: V3,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Copy, Debug)]
struct Target {
    slot: usize,
    joined: u32,
    /// When (view time) they were first shown dead
    gone_at: Option<f32>,
}

/// Whom a dead player watches, and how
#[derive(Default)]
pub struct Watch {
    /// The round's number and the watcher's slot it began in
    key: Option<(u16, usize)>,
    /// When (view time) watching began, once the death view was over
    started: Option<f32>,
    target: Option<Target>,
    pub mode: WatchMode,
    /// Last target eye pose, slot and feet position. Retained after the target is lost.
    last: Option<(Pose, usize, V3)>,
}

impl Watch {
    fn reset(&mut self) {
        *self = Watch { mode: self.mode, ..Watch::default() };
    }

    /// Once a frame
    pub fn update(&mut self, cx: &WatchContext) {
        let dead = cx.sim.players.get(cx.me).filter(|p| p.active && p.respawn_at.is_some());
        let Some(me) = dead.filter(|_| cx.connected && (cx.round.phase != Phase::Open || cx.left_out)) else {
            self.reset();
            return;
        };
        let key = (cx.round.number, cx.me);
        if self.key != Some(key) {
            self.reset();
            self.key = Some(key);
        }
        let now = cx.frame.time;
        if self.started.is_none() {
            // A late joiner sitting out has no fall to watch first
            if me.hit.is_some_and(|h| now < h.start + DEATH_VIEW) {
                return;
            }
            self.started = Some(now);
        }
        if let Some(t) = self.target.as_mut() {
            // Still the same person, on the same side: a slot can change hands between two
            // snapshots
            let same = cx.seen(t.slot).is_some_and(|s| s.joined == t.joined)
                && cx.sim.players.get(t.slot).is_some_and(|p| p.active && p.joined == t.joined)
                && cx.on_side(t.slot);
            if !same {
                self.target = None;
            } else if cx.seen(t.slot).is_some_and(|s| s.dead.is_some()) {
                // Shown dead: followed a moment, then let go. The newest snapshot can know
                // sooner, but until the screen shows it they are followed as they are seen
                let gone = *t.gone_at.get_or_insert(now);
                if now - gone >= TARGET_GONE {
                    self.target = None;
                }
            } else {
                t.gone_at = None;
            }
        }
        if self.target.is_none() {
            self.target = cx.candidates().first().map(|&slot| self.aim_at(cx, slot));
        }
    }

    fn aim_at(&self, cx: &WatchContext, slot: usize) -> Target {
        Target { slot, joined: cx.sim.players[slot].joined, gone_at: None }
    }

    /// The next one to watch, in slot order. Only once watching has started.
    pub fn next(&mut self, cx: &WatchContext) {
        self.step(cx, true);
    }

    pub fn previous(&mut self, cx: &WatchContext) {
        self.step(cx, false);
    }

    fn step(&mut self, cx: &WatchContext, forward: bool) {
        if self.started.is_none() {
            return;
        }
        let slots = cx.candidates();
        let here = self.target.map(|t| t.slot);
        let pick = match (forward, here) {
            (true, Some(h)) => slots.iter().find(|&&s| s > h).or(slots.first()),
            (false, Some(h)) => slots.iter().rev().find(|&&s| s < h).or(slots.last()),
            (_, None) => slots.first(),
        };
        if let Some(&slot) = pick {
            self.target = Some(self.aim_at(cx, slot));
        }
    }

    pub fn toggle_mode(&mut self) {
        self.mode = if self.mode == WatchMode::Eyes { WatchMode::Behind } else { WatchMode::Eyes };
    }

    /// Returns the slot and feet position associated with the last target eye pose. Retained for
    /// room selection while that view is held.
    pub fn standing(&self) -> Option<(usize, V3)> {
        self.last.map(|(_, slot, feet)| (slot, feet))
    }

    /// Whether the player is dead in a round. Reserves F for watch controls, including during the
    /// initial death delay.
    pub fn in_round(&self) -> bool {
        self.key.is_some()
    }

    /// Whether the death delay is over and watching has started. Until then, the player's own death
    /// camera is shown.
    pub fn watching(&self) -> bool {
        self.started.is_some()
    }

    /// Whom it watches, while they are alive
    pub fn target(&self) -> Option<usize> {
        self.target.filter(|t| t.gone_at.is_none()).map(|t| t.slot)
    }

    /// The camera: at the watched player's eyes, or behind them, as the view shows them. Once
    /// they are gone, the last view of them, held. None before watching starts, or with no one
    /// ever to watch, which leaves the dead player's own death view.
    pub fn camera(&mut self, cx: &WatchContext) -> Option<Pose> {
        self.started?;
        if let Some(s) = self.target().and_then(|slot| cx.seen(slot)) {
            let eye = cx.sim.eye_seen(s.feet, s.crouched, s.peek, &s.peek_state, s.look.0);
            let (yaw, pitch) = Input { yaw: s.look.0, pitch: s.look.1, ..Input::default() }.look();
            self.last = Some((Pose { eye, yaw, pitch }, s.slot, s.feet));
        }
        let (eyes, _, feet) = self.last?;
        Some(match self.mode {
            WatchMode::Eyes => eyes,
            WatchMode::Behind => behind(cx.sim, eyes, BEHIND, RISE, 0.0, &cx.sim.standing_rooms(feet, None).0),
        })
    }
}

/// Places the camera `distance` behind the eye and `rise` above that point. Adds `orbit` degrees to
/// the yaw before computing the desired position. Traces the central ray and four rays offset by
/// `SPREAD`, then stops `CLEARANCE` short of the nearest hit. This approximates a camera volume to
/// reduce near-plane clipping. The faces of `rooms`, the rooms the one watched stands in, stop it
/// too, wherever the eyes are: it stays in the player's room, as the original keeps it, and the
/// view is drawn from that room.
pub fn behind(sim: &Sim, from: Pose, distance: f32, rise: f32, orbit: f32, rooms: &[u32]) -> Pose {
    let yaw = from.yaw + orbit;
    let (y, p) = (yaw.to_radians(), from.pitch.to_radians());
    // Along the look, in map space
    let ahead = [-y.sin() * p.cos(), p.sin(), y.cos() * p.cos()];
    let e = from.eye;
    let want = [e[0] - ahead[0] * distance, e[1] - ahead[1] * distance + rise, e[2] - ahead[2] * distance];
    let line = [want[0] - e[0], want[1] - e[1], want[2] - e[2]];
    let length = (line[0] * line[0] + line[1] * line[1] + line[2] * line[2]).sqrt();
    if length < 1e-3 {
        return Pose { yaw, ..from };
    }
    let right = [y.cos(), 0.0, y.sin()];
    let offsets = [[0.0; 3], right, right.map(|v| -v), [0.0, 1.0, 0.0], [0.0, -1.0, 0.0]];
    // Traced past where it is wanted by the clearance, so a wall just beyond is kept off too
    let beyond = (length + CLEARANCE) / length;
    let reach = offsets.iter().map(|o| {
        let a = [0, 1, 2].map(|k| e[k] + o[k] * SPREAD);
        let b = [0, 1, 2].map(|k| a[k] + line[k] * beyond);
        sim.camera_reach(a, b, rooms)
    }).fold(f32::INFINITY, f32::min);
    let go = (reach - CLEARANCE).clamp(0.0, length) / length;
    Pose { eye: [0, 1, 2].map(|k| e[k] + line[k] * go), yaw, pitch: from.pitch }
}

/// The original's third-person camera, as its own view places it: from the head, 200 back and
/// 100 (plus the rise) up, turned by the aim (heading and pitch); a ray from the head toward that place
/// against the whole level stops it 35 units in front of what it meets. It looks at a point 100
/// ahead of the head and 50 up.
pub const THIRD_BACK: f32 = 200.0;
pub const THIRD_UP: f32 = 100.0;
pub const THIRD_AHEAD: f32 = 100.0;
pub const THIRD_LOOK_UP: f32 = 50.0;
pub const THIRD_STOP: f32 = 35.0;
/// The rise: when the camera is pulled in, it climbs up to 50 over the man, by 0.002 of the
/// difference of the squared horizontal lengths, moving 5% of the way each frame
pub const THIRD_RISE_MOST: f32 = 50.0;
pub const THIRD_RISE_SCALE: f32 = 0.002;
pub const THIRD_RISE_RATE: f32 = 0.05;

/// The way the aim points, from the heading and pitch (degrees)
pub fn aim_vector(yaw: f32, pitch: f32) -> V3 {
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    [-y.sin() * p.cos(), p.sin(), y.cos() * p.cos()]
}

/// `v` turned by the shortest arc that takes the fixed world axis +z onto `aim`: the turn the
/// original gives the camera's offset and look-ahead. With the aim straight back along -z the arc
/// is a half turn round the up axis.
pub fn turned_by_aim(aim: V3, v: V3) -> V3 {
    let sin = (aim[0] * aim[0] + aim[1] * aim[1]).sqrt();
    if sin < 0.0001 {
        return if aim[2] > 0.0 { v } else { [-v[0], v[1], -v[2]] };
    }
    let cos = aim[2].clamp(-1.0, 1.0);
    // The axis is +z x aim, unit length
    let k = [-aim[1] / sin, aim[0] / sin, 0.0];
    let kv = k[0] * v[0] + k[1] * v[1];
    let cross = [k[1] * v[2] - k[2] * v[1], k[2] * v[0] - k[0] * v[2], k[0] * v[1] - k[1] * v[0]];
    [0, 1, 2].map(|i| v[i] * cos + cross[i] * sin + k[i] * kv * (1.0 - cos))
}

/// Where the camera wants to be and what it looks at, from the head, the aim and the rise: the
/// offset (0, 100, -`back`) and the look-ahead (0, 0, 100) turned by the aim, then the rise and the
/// look's lift added straight up
pub fn third_person_want(head: V3, yaw: f32, pitch: f32, back: f32, rise: f32) -> (V3, V3) {
    let aim = aim_vector(yaw, pitch);
    let offset = turned_by_aim(aim, [0.0, THIRD_UP, -back]);
    let ahead = turned_by_aim(aim, [0.0, 0.0, THIRD_AHEAD]);
    let want = [head[0] + offset[0], head[1] + offset[1] + rise, head[2] + offset[2]];
    let look = [head[0] + ahead[0], head[1] + ahead[1] + THIRD_LOOK_UP, head[2] + ahead[2]];
    (want, look)
}

/// The least the view's way to the look point may run along the aim's heading, in units, and the
/// run below which its sideways part is given up for the aim's own heading: a camera that would
/// sit level with or past the look point (looking steeply down) keeps looking the way the man
/// faces instead of swinging round to the other side
const LOOK_FORWARD_LEAST: f32 = 1.0;
const LOOK_FOLLOW: f32 = 10.0;

/// The pose at `eye` looking at `look`, the level horizon kept, the heading never turned more than
/// a right angle from the aim's `yaw`
pub fn look_pose(eye: V3, look: V3, yaw: f32) -> Pose {
    let v = [look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]];
    let facing = [-yaw.to_radians().sin(), yaw.to_radians().cos()];
    let along = v[0] * facing[0] + v[2] * facing[1];
    let side = [v[0] - facing[0] * along, v[2] - facing[1] * along];
    let keep = (along / LOOK_FOLLOW).clamp(0.0, 1.0);
    let run = along.max(LOOK_FORWARD_LEAST);
    let h = [facing[0] * run + side[0] * keep, facing[1] * run + side[1] * keep];
    Pose { eye, yaw: (-h[0]).atan2(h[1]).to_degrees(), pitch: v[1].atan2((h[0] * h[0] + h[1] * h[1]).sqrt()).to_degrees() }
}

/// The pose of a camera at `eye` on its way to `goal`, still looking at `look`: at the point itself, the
/// level horizon kept, unless the place it goes to is one `look_pose` steadies (the look point nearly
/// under it), when it is steadied the same way
pub fn glide_pose(eye: V3, goal: V3, look: V3, yaw: f32) -> Pose {
    let facing = [-yaw.to_radians().sin(), yaw.to_radians().cos()];
    if (look[0] - goal[0]) * facing[0] + (look[2] - goal[2]) * facing[1] < LOOK_FOLLOW {
        return look_pose(eye, look, yaw);
    }
    let v = [look[0] - eye[0], look[1] - eye[1], look[2] - eye[2]];
    Pose { eye, yaw: (-v[0]).atan2(v[2]).to_degrees(), pitch: v[1].atan2((v[0] * v[0] + v[2] * v[2]).sqrt()).to_degrees() }
}

/// The camera's pose from the head `head`, the heading `yaw` (degrees) and the rise now, `back`
/// units back; and the rise it is going toward
pub fn third_person(sim: &Sim, head: V3, yaw: f32, pitch: f32, back: f32, rise: f32) -> (Pose, f32) {
    let (want, look) = third_person_want(head, yaw, pitch, back, rise);
    let line = [want[0] - head[0], want[1] - head[1], want[2] - head[2]];
    let length = (line[0] * line[0] + line[1] * line[1] + line[2] * line[2]).sqrt();
    let eye = if length < 1e-3 {
        head
    } else {
        let dir = line.map(|v| v / length);
        match sim.world.raycast(head, dir, length) {
            Some(hit) => [0, 1, 2].map(|k| head[k] + dir[k] * (hit - THIRD_STOP).max(0.0)),
            None => want,
        }
    };
    // And kept that far out of whatever is beside it
    let eye = sim.world.push_out(eye, THIRD_STOP);
    let pose = look_pose(eye, look, yaw);
    let horizontal = |a: V3, b: V3| (a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2);
    let target = ((horizontal(look, want) - horizontal(look, eye)) * THIRD_RISE_SCALE).clamp(0.0, THIRD_RISE_MOST);
    (pose, target)
}

/// One frame of the rise going toward `target`
pub fn third_person_rise(rise: f32, target: f32) -> f32 {
    rise + (target - rise) * THIRD_RISE_RATE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::lab::{demo_setup, team_setup};
    use crate::net::proto::Setup;
    use crate::net::setup::build_sim;
    use crate::sim::{Side, Struck};

    /// Me (slot 0) dead on Blue, having fallen at time 0; Blue in slots 1 and 3, Gold in 2. With
    /// no sides, the same without them.
    fn game(team: bool) -> Sim {
        let setup = if team { team_setup() } else { Setup { pvp: true, ..demo_setup() } };
        let mut sim = build_sim(&setup).unwrap();
        for (i, side) in [Side::Blue, Side::Blue, Side::Gold, Side::Blue].into_iter().enumerate() {
            sim.add_player([-300.0 + i as f32 * 150.0, 0.0, 0.0]);
            sim.players[i].side = team.then_some(side);
        }
        sim.players[0].respawn_at = Some(10.0);
        sim.players[0].hit = Some(Struck { motion: "thdu_1", start: 0.0, zone: 0 });
        sim
    }

    /// The screen at `time`, showing everyone as they are
    fn frame(sim: &Sim, time: f32) -> Frame {
        let players = sim.players.iter().enumerate().filter(|(_, p)| p.active).map(|(slot, p)| Seen {
            slot, feet: p.player.pos, look: p.look, dead: p.respawn_at, crouched: p.player.crouched, peek: p.peek, peek_state: p.peek_state, joined: p.joined,
        }).collect();
        Frame { time, players, ..Frame::default() }
    }

    fn live() -> RoundState {
        RoundState { phase: Phase::Live, number: 1, ..RoundState::default() }
    }

    /// Update the watch with what the screen shows, and give back what it was given
    fn at<'a>(watch: &mut Watch, sim: &'a Sim, view: &'a Frame, round: RoundState) -> WatchContext<'a> {
        let cx = WatchContext { sim, frame: view, me: 0, round, team_game: sim.bases.iter().all(|b| !b.is_empty()), connected: true, left_out: false };
        watch.update(&cx);
        cx
    }

    fn kill(sim: &mut Sim, slot: usize) {
        sim.players[slot].respawn_at = Some(99.0);
    }

    #[test]
    fn one_with_no_man_left_watches_the_others_outside_rounds_too() {
        let mut sim = game(false);
        sim.players[0].respawn_at = Some(f32::INFINITY);
        let view = frame(&sim, 3.0);
        let mut w = Watch::default();
        let mut cx = WatchContext { sim: &sim, frame: &view, me: 0, round: RoundState::default(), team_game: false, connected: true, left_out: false };
        w.update(&cx);
        assert!(!w.watching(), "he comes back or goes on");
        cx.left_out = true;
        w.update(&cx);
        let first = w.target().expect("watches one of them");
        w.next(&cx);
        assert_ne!(w.target(), Some(first));
        w.previous(&cx);
        assert_eq!(w.target(), Some(first));
    }

    #[test]
    fn after_the_fall_it_watches_the_first_living_teammate_and_never_the_other_side() {
        let sim = game(true);
        let mut w = Watch::default();
        let view = frame(&sim, 1.0);
        let cx = at(&mut w, &sim, &view, live());
        // The fall first: no watching, and the keys do nothing yet (nor F to the player's own)
        w.next(&cx);
        assert_eq!((w.in_round(), w.watching(), w.target(), w.camera(&cx)), (true, false, None, None));
        let view = frame(&sim, DEATH_VIEW + 0.1);
        let cx = at(&mut w, &sim, &view, live());
        assert_eq!(w.target(), Some(1));
        // Round the living teammates, in slot order, never Gold's
        w.next(&cx);
        assert_eq!(w.target(), Some(3));
        w.next(&cx);
        assert_eq!(w.target(), Some(1));
        w.previous(&cx);
        assert_eq!(w.target(), Some(3));
    }

    #[test]
    fn a_teammate_who_dies_is_watched_a_moment_then_the_next() {
        let mut sim = game(true);
        let mut w = Watch::default();
        let view = frame(&sim, 3.0);
        let cx = at(&mut w, &sim, &view, live());
        let last = w.camera(&cx).unwrap();
        kill(&mut sim, 1);
        // Shown dead: the view holds where they were
        for t in [3.1, 3.1 + TARGET_GONE - 0.05] {
            let view = frame(&sim, t);
            let cx = at(&mut w, &sim, &view, live());
            assert_eq!((w.target(), w.camera(&cx)), (None, Some(last)));
        }
        let view = frame(&sim, 3.1 + TARGET_GONE);
        at(&mut w, &sim, &view, live());
        assert_eq!(w.target(), Some(3));
    }

    #[test]
    fn a_death_not_yet_on_screen_is_not_held_until_it_is() {
        let mut sim = game(true);
        let mut w = Watch::default();
        at(&mut w, &sim, &frame(&sim, 3.0), live());
        assert_eq!(w.target(), Some(1));
        // The newest snapshot has them dead, but the screen, behind it, still shows them moving
        kill(&mut sim, 1);
        let mut view = frame(&sim, 3.1);
        view.players[1].dead = None;
        view.players[1].feet[0] += 30.0;
        let cx = at(&mut w, &sim, &view, live());
        let moving = w.camera(&cx).unwrap();
        assert_eq!((w.target(), moving.eye[0]), (Some(1), view.players[1].feet[0]));
        // Shown dead at 4: the view holds from there for the whole while, then moves on
        for t in [4.0, 4.0 + TARGET_GONE - 0.05] {
            let view = frame(&sim, t);
            let cx = at(&mut w, &sim, &view, live());
            assert_eq!((w.target(), w.camera(&cx)), (None, Some(moving)), "at {t}");
        }
        at(&mut w, &sim, &frame(&sim, 4.0 + TARGET_GONE), live());
        assert_eq!(w.target(), Some(3));
    }

    #[test]
    fn with_no_one_left_the_last_view_is_held() {
        let mut sim = game(true);
        let mut w = Watch::default();
        let view = frame(&sim, 3.0);
        let cx = at(&mut w, &sim, &view, live());
        w.next(&cx);
        assert_eq!(w.target(), Some(3));
        let (held, feet) = (w.camera(&cx).unwrap(), sim.players[3].player.pos);
        kill(&mut sim, 1);
        kill(&mut sim, 3);
        // However the slot changes after, the view stays, and is drawn from where they stood
        sim.players[3].player.pos = [400.0, 0.0, 400.0];
        let view = frame(&sim, 9.0);
        let cx = at(&mut w, &sim, &view, live());
        assert_eq!((w.target(), w.camera(&cx), w.standing()), (None, Some(held), Some((3, feet))));
    }

    #[test]
    fn one_who_leaves_or_is_replaced_is_let_go_at_once() {
        let mut sim = game(true);
        let mut w = Watch::default();
        at(&mut w, &sim, &frame(&sim, 3.0), live());
        assert_eq!(w.target(), Some(1));
        // One who changes side is let go at once too, not held as a death is
        sim.players[1].side = Some(Side::Gold);
        at(&mut w, &sim, &frame(&sim, 3.05), live());
        assert_eq!(w.target(), Some(3));
        sim.players[1].side = Some(Side::Blue);
        let view = frame(&sim, 3.07);
        let cx = at(&mut w, &sim, &view, live());
        w.previous(&cx);
        assert_eq!(w.target(), Some(1));
        sim.remove_player(1);
        at(&mut w, &sim, &frame(&sim, 3.1), live());
        assert_eq!(w.target(), Some(3));
        // Between two snapshots slot 3 changes hands: someone new, on Gold
        sim.players[3].joined = 77;
        sim.players[3].side = Some(Side::Gold);
        at(&mut w, &sim, &frame(&sim, 3.2), live());
        assert_eq!(w.target(), None, "the new player in slot 3 is not followed");
    }

    #[test]
    fn without_a_side_in_a_team_game_there_is_no_one_to_watch() {
        let mut sim = game(true);
        sim.players[0].side = None;
        let mut w = Watch::default();
        let view = frame(&sim, 3.0);
        let cx = at(&mut w, &sim, &view, live());
        assert!(w.watching());
        assert_eq!((w.target(), w.camera(&cx)), (None, None));
    }

    #[test]
    fn without_sides_anyone_may_be_watched() {
        let sim = game(false);
        let mut w = Watch::default();
        let view = frame(&sim, 3.0);
        let cx = at(&mut w, &sim, &view, live());
        assert_eq!(w.target(), Some(1));
        w.next(&cx);
        assert_eq!(w.target(), Some(2));
    }

    #[test]
    fn only_the_dead_watch_and_only_in_rounds() {
        let mut sim = game(true);
        let mut w = Watch::default();
        at(&mut w, &sim, &frame(&sim, 3.0), RoundState::default());
        assert!(!w.watching() && !w.in_round(), "open play comes back instead");
        at(&mut w, &sim, &frame(&sim, 3.0), live());
        assert!(w.watching());
        sim.players[0].respawn_at = None;
        at(&mut w, &sim, &frame(&sim, 3.1), live());
        assert!(!w.watching() && !w.in_round());
    }

    #[test]
    fn a_new_round_starts_over_and_a_late_joiner_watches_at_once() {
        let mut sim = game(true);
        let mut w = Watch::default();
        let view = frame(&sim, 3.0);
        let cx = at(&mut w, &sim, &view, live());
        w.next(&cx);
        assert_eq!(w.target(), Some(3));
        // Sitting out the next round: no fall, so no wait, and the first teammate again
        sim.players[0].hit = None;
        let round = RoundState { number: 2, ..live() };
        at(&mut w, &sim, &frame(&sim, 3.1), round);
        assert_eq!(w.target(), Some(1));
    }

    #[test]
    fn the_view_through_the_eyes_is_theirs_crouched_and_leaning() {
        let mut sim = game(true);
        sim.players[1].player.crouched = true;
        // His eyes have sunk all the way
        sim.players[1].eye_drop = sim.world.params().step_eye(0.0, true, false, 10.0);
        sim.players[1].peek = Some(crate::sim::peek::Peek { right: true, crouched: true, frame: 6.0, returning: false });
        sim.players[1].look = (crate::sim::quantize(30.0), crate::sim::quantize(-10.0));
        let mut w = Watch::default();
        let view = frame(&sim, 3.0);
        let cx = at(&mut w, &sim, &view, live());
        let pose = w.camera(&cx).unwrap();
        assert_eq!(pose.eye, sim.eye(1));
        assert!((pose.yaw - 30.0).abs() < 0.01 && (pose.pitch + 10.0).abs() < 0.01);
    }

    /// How far a point is inside the box room's walls, floor and ceiling
    fn inside(p: V3) -> f32 {
        let (hx, hz) = (crate::demo::WIDTH / 2.0, crate::demo::DEPTH / 2.0);
        [hx - p[0].abs(), hz - p[2].abs(), p[1], crate::demo::HEIGHT - p[1]].into_iter().fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn the_third_person_camera_is_the_originals_and_stops_35_short_of_a_wall_then_rises() {
        let sim = build_sim(&demo_setup()).unwrap();
        // In the open: 200 back, 100 up, looking at 100 ahead and 50 up; no rise wanted
        let (cam, target) = third_person(&sim, [0.0, 165.0, 0.0], 0.0, 0.0, THIRD_BACK, 0.0);
        assert!((cam.eye[0]).abs() < 0.01 && (cam.eye[1] - 265.0).abs() < 0.01 && (cam.eye[2] + 200.0).abs() < 0.01, "{:?}", cam.eye);
        assert!(cam.yaw.abs() < 0.01 && (cam.pitch - (-50.0f32).atan2(300.0).to_degrees()).abs() < 0.01, "{cam:?}");
        assert_eq!(target, 0.0);
        // A wall right behind: the camera is 35 in front of it along the ray, and the rise goes up
        let (cam, target) = third_person(&sim, [0.0, 165.0, -450.0], 0.0, 0.0, THIRD_BACK, 0.0);
        assert!(inside(cam.eye) >= THIRD_STOP * 0.4, "the camera at {:?} is {} inside", cam.eye, inside(cam.eye));
        assert!(cam.eye[2] > -650.0 && target > 0.0 && target <= THIRD_RISE_MOST, "{:?} {target}", cam.eye);
        // Looking up or down swings the camera round the head with the look, as in first person
        let level = third_person(&sim, [0.0, 165.0, 0.0], 0.0, 0.0, THIRD_BACK, 0.0).0;
        let up = third_person(&sim, [0.0, 165.0, 0.0], 0.0, 30.0, THIRD_BACK, 0.0).0;
        let down = third_person(&sim, [0.0, 165.0, 0.0], 0.0, -30.0, THIRD_BACK, 0.0).0;
        // (looking down, the demo room's ceiling stops the camera short and it is kept 35 under it, which turns the view less)
        assert!((up.pitch - level.pitch - 30.0).abs() < 0.5 && down.pitch < level.pitch - 20.0, "{level:?} {up:?} {down:?}");
        assert!(up.eye[1] < level.eye[1] && down.eye[1] > level.eye[1] - 0.01 && down.eye[2] > level.eye[2], "{level:?} {up:?} {down:?}");
        // The rise moves 5% of the way each frame
        assert!((third_person_rise(0.0, 50.0) - 2.5).abs() < 1e-5);
    }

    #[test]
    fn a_third_person_camera_beside_a_wall_is_pushed_35_out_of_it() {
        let sim = build_sim(&demo_setup()).unwrap();
        // The head 10 from the side wall, the ray to the camera running along it
        let wall = sim.world.raycast([0.0, 165.0, 0.0], [1.0, 0.0, 0.0], 5000.0).expect("a side wall");
        let cam = third_person(&sim, [wall - 10.0, 165.0, 0.0], 0.0, 0.0, THIRD_BACK, 0.0).0;
        assert!((cam.eye[0] - (wall - THIRD_STOP)).abs() < 0.5, "{:?}, the wall at {wall}", cam.eye);
    }

    #[test]
    fn the_offset_is_the_shortest_arc_from_world_z_to_the_aim_as_logged() {
        // (aim, the offset the original logged for it), from its own camera
        let rows: [(V3, V3); 6] = [
            ([0.0, 0.0, 1.0], [0.0, 100.0, -200.0]),
            ([0.0, 0.866, 0.5], [0.0, -123.6, -186.3]),
            ([0.0, -0.866, 0.5], [0.0, 223.2, -12.9]),
            ([0.498, 0.867, 0.0], [-142.8, -148.6, -86.7]),
            ([0.0, 0.866, -0.5], [0.0, -223.2, 12.9]),
            ([0.0, -0.866, -0.5], [0.0, 123.6, 186.3]),
        ];
        for (aim, logged) in rows {
            let got = turned_by_aim(aim, [0.0, 100.0, -200.0]);
            assert!((0..3).all(|i| (got[i] - logged[i]).abs() < 1.5), "aim {aim:?}: {got:?}, logged {logged:?}");
            // The look-ahead is 100 along the aim itself
            let ahead = turned_by_aim(aim, [0.0, 0.0, 100.0]);
            assert!((0..3).all(|i| (ahead[i] - aim[i] * 100.0).abs() < 0.2), "{ahead:?}");
        }
        // Straight back along -z with the aim level, a half turn about up
        assert_eq!(turned_by_aim([0.0, 0.0, -1.0], [0.0, 100.0, -200.0]), [0.0, 100.0, 200.0]);
    }

    #[test]
    fn looking_steeply_down_never_swings_the_camera_round_to_the_other_side() {
        for yaw in [0.0f32, 30.0, 60.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0] {
            let mut pitch = -60.0f32;
            while pitch >= -89.0 {
                let (want, look) = third_person_want([0.0, 165.0, 0.0], yaw, pitch, THIRD_BACK, 0.0);
                let pose = look_pose(want, look, yaw);
                let turn = ((pose.yaw - yaw + 540.0).rem_euclid(360.0) - 180.0).abs();
                assert!(turn < 90.0, "heading {yaw}, pitch {pitch}: the view faces {} ({turn} off)", pose.yaw);
                if yaw == 0.0 {
                    assert!(turn < 1.0, "heading 0, pitch {pitch}: the view faces {}", pose.yaw);
                }
                pitch -= 1.0;
            }
        }
    }

    #[test]
    fn a_view_that_does_not_swing_is_the_original_view() {
        // Facing +z, 14 up: the camera behind, and the pose is the plain look from it at the look point
        let (want, look) = third_person_want([0.0, 165.0, 0.0], 0.0, 14.0, THIRD_BACK, 0.0);
        let pose = look_pose(want, look, 0.0);
        let v = [look[0] - want[0], look[1] - want[1], look[2] - want[2]];
        assert!(pose.yaw.abs() < 0.01 && (pose.pitch - v[1].atan2(v[2]).to_degrees()).abs() < 0.01, "{pose:?}");
    }

    #[test]
    fn the_camera_behind_stops_short_of_walls_corners_and_the_ceiling() {
        let sim = build_sim(&demo_setup()).unwrap();
        let pose = |eye: V3, yaw: f32, pitch: f32| Pose { eye, yaw, pitch };
        // In the open, the whole way back
        let cam = behind(&sim, pose([0.0, 165.0, 0.0], 0.0, 0.0), BEHIND, RISE, 0.0, &[]);
        assert!((cam.eye[2] + BEHIND).abs() < 0.01 && (cam.eye[1] - 205.0).abs() < 0.01, "{:?}", cam.eye);
        for (name, from, distance, orbit) in [
            ("a wall right behind", pose([0.0, 165.0, -450.0], 0.0, 0.0), BEHIND, 0.0),
            ("a corner", pose([450.0, 165.0, -450.0], 45.0, 0.0), BEHIND, 0.0),
            ("the ceiling, looking down", pose([0.0, 165.0, 0.0], 0.0, -70.0), BEHIND, 0.0),
            ("turned round and further back", pose([0.0, 165.0, -400.0], 0.0, 0.0), 400.0, 180.0),
            ("the far corner, turned", pose([400.0, 165.0, 400.0], 0.0, 0.0), 300.0, 45.0),
        ] {
            let cam = behind(&sim, from, distance, RISE, orbit, &[]);
            assert!(inside(cam.eye) >= 4.0, "{name}: the camera at {:?} is {} inside", cam.eye, inside(cam.eye));
        }
    }

    #[test]
    fn the_camera_behind_keeps_out_of_the_walls_where_rooms_overlap() {
        // citystreet_large's killhouse, where rooms 1 and 3 overlap (see the bullet test in sim)
        let setup = Setup { map: "data/map/m00/citystreet_large.map".to_string(), ..demo_setup() };
        let Ok(sim) = build_sim(&setup) else { return };
        let feet = [33533.0, 32887.0, 34907.4];
        for yaw in [0.0f32, 90.0, 133.3, 180.0, 270.0, 313.3] {
            let from = Pose { eye: [feet[0], feet[1] + 165.0, feet[2]], yaw, pitch: 0.0 };
            let cam = behind(&sim, from, BEHIND, RISE, 0.0, &sim.standing_rooms(feet, None).0);
            let d = ((cam.eye[0] - from.eye[0]).powi(2) + (cam.eye[1] - from.eye[1]).powi(2) + (cam.eye[2] - from.eye[2]).powi(2)).sqrt();
            // Nothing between the eyes and the camera, nor just past it
            let past = [0, 1, 2].map(|k| from.eye[k] + (cam.eye[k] - from.eye[k]) * (d + 6.0) / d.max(1e-3));
            assert!(sim.line_reach(from.eye, past) >= d + 5.9, "at {yaw} degrees, the camera {d} back is at a wall");
        }
    }

    // CL02's upper landing (room 107), by the stairs: the eyes are inside the volume of the room
    // above (207), so the rooms around them are 207's alone, and the line back from them met
    // neither 107's wall 56 units behind nor the house's outside wall. The camera went out of the
    // house, where nothing but the player's rooms is drawn: black all round. It stays in the
    // player's room, as the original keeps it (PORTALS.md, rm05 in third person).
    #[test]
    fn the_camera_behind_stays_inside_the_players_room_when_the_eyes_are_in_the_room_above() {
        let path = std::path::Path::new("data/map/cl02/cl02.map");
        if !path.exists() {
            return;
        }
        let level = std::rc::Rc::new(crate::map::read(path).expect("cl02"));
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let sim = Sim::new(level, world, config, None, Vec::new());
        let feet = [32738.7, 33577.0, 28844.6];
        let from = Pose { eye: [feet[0], feet[1] + 165.0, feet[2]], yaw: -123.4, pitch: -14.4 };
        let rooms = sim.standing_rooms(feet, None).0;
        assert_eq!(rooms, [107]);
        let cam = behind(&sim, from, BEHIND, RISE, 0.0, &rooms);
        let d = ((cam.eye[0] - from.eye[0]).powi(2) + (cam.eye[1] - from.eye[1]).powi(2) + (cam.eye[2] - from.eye[2]).powi(2)).sqrt();
        assert!(d < 56.0, "the camera is {d} back, past the landing's wall 56 back");
    }
}
