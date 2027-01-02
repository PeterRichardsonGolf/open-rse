//! What the other players' bodies are doing. A snapshot says where a player is and whether they
//! are firing, reloading or throwing, but not how they walk: that is told from how they are seen
//! to move, which way they face, and how fast.

use std::collections::HashMap;

use crate::sim::movement::{Movement, Reloading, forward, hip_turn, loaded_pace as ground_pace, animation_pace, right, slowdown_sloped, slowdown_tired};

type V3 = [f32; 3];

/// How quickly the velocity seen follows the movement, per second
const SMOOTHING: f32 = 12.0;

/// Slower than this (units a second, at normal speed) is standing still to the sim's own poses, which shots are judged
/// on: they are as every recording was made. What is drawn goes by `still_below`.
const STILL: f32 = 60.0;

/// Slower than this (units a second, at normal speed) a man so placed is drawn standing still: halfway from standing
/// to the slowest pace he can go at, whichever way, as the other ways of going are told apart halfway between their paces
pub fn still_below(crouched: bool, load: Option<u32>, wounds: u8, leg_wounds: u8, fatigued: bool) -> f32 {
    use Movement::*;
    [Walk, Run, Back, RunBack, WalkLeft, StrafeLeft, WalkRight, StrafeRight]
        .into_iter()
        .map(|m| ground_pace(m, crouched, load, wounds, leg_wounds, fatigued))
        .fold(f32::INFINITY, f32::min)
        / 2.0
}

/// Going more than this far to the side for each unit forward or back (about 13.5 degrees off,
/// half the 27 a diagonal goes) is going to the side as well
const SIDEWAYS: f32 = 0.24;

/// Further than this in a frame (or between two snapshots) is not walking but being put somewhere else
pub const TELEPORT: f32 = 250.0;

/// What a player is doing besides moving, as the snapshots say. Progress is from 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Doing {
    pub throwing: Option<f32>,
    pub reloading: Option<Reloading>,
    pub firing: bool,
    /// Crouched, which moves at other paces
    pub crouched: bool,
    pub wounds: u8,
    pub leg_wounds: u8,
    /// What it carries, while that slows it (`Sim::load_pace`)
    pub load: Option<u32>,
    /// Tired by the campaign (`Sim::tired`)
    pub fatigued: bool,
    /// How many times as long its motions take for the way up (`movement::Climb`)
    pub slope: f32,
}

struct State {
    last: Option<V3>,
    /// Ground velocity (map x and z), smoothed
    velocity: [f32; 2],
    movement: Movement,
    frame: f32,
}

/// The animation of each player in view
#[derive(Default)]
pub struct Animators {
    players: HashMap<usize, State>,
    /// These are the sim's poses for judging shots, not what is drawn
    for_hits: bool,
    /// Motions play at the original's clock (`Sim::motion_clock`)
    pub motion_clock: bool,
}

impl Animators {
    /// The animators the sim poses its men with to judge shots (see `STILL`)
    pub fn for_hits() -> Animators {
        Animators { for_hits: true, ..Animators::default() }
    }

    /// Forget a player, so that they start again from standing when they next appear
    pub fn forget(&mut self, slot: usize) {
        self.players.remove(&slot);
    }

    /// Whether no player's animation is remembered
    pub fn is_empty(&self) -> bool {
        self.players.is_empty()
    }

    /// Advance a player's animation by `dt` seconds, given where they are seen now and where they
    /// face (`yaw`, degrees, as a camera's). `frames` says how long each movement's animation is,
    /// `speed_scale` how fast players move compared to normal and `anim_pace` how fast the animation
    /// plays compared to the feet. Returns the movement and the frame of it to show (but for a
    /// reload, whose frame follows its progress and which motion is drawn for it).
    pub fn update(&mut self, slot: usize, pos: V3, yaw: f32, dt: f32, doing: Doing, frames: impl Fn(Movement) -> f32, speed_scale: f32, anim_pace: f32) -> (Movement, f32) {
        let s = self.players.entry(slot).or_insert(State { last: None, velocity: [0.0; 2], movement: Movement::Idle, frame: 0.0 });
        if let (Some(last), true) = (s.last, dt > 0.0) {
            let moved = [pos[0] - last[0], pos[2] - last[2]];
            if moved[0].hypot(moved[1]) > TELEPORT {
                s.velocity = [0.0; 2];
            } else {
                let k = 1.0 - (-dt * SMOOTHING).exp();
                for i in 0..2 {
                    s.velocity[i] += (moved[i] / dt - s.velocity[i]) * k;
                }
            }
        }
        s.last = Some(pos);

        let scale = crate::motion::scale(self.motion_clock);
        let up = slowdown_sloped(doing.load, doing.wounds, doing.fatigued, doing.slope) / slowdown_tired(doing.load, doing.wounds, doing.fatigued);
        let pace = |m: Movement| ground_pace(m, doing.crouched, doing.load, doing.wounds, doing.leg_wounds, doing.fatigued) * up * scale;
        let still = if self.for_hits { STILL } else { still_below(doing.crouched, doing.load, doing.wounds, doing.leg_wounds, doing.fatigued) * scale };
        let walking = locomotion(s.velocity, yaw, speed_scale, still, pace);
        let now = match (walking, doing) {
            (m, _) if m != Movement::Idle => m,
            (_, Doing { throwing: Some(_), .. }) => Movement::Throw,
            (_, Doing { reloading: Some(_), .. }) => Movement::Reload,
            (_, Doing { firing: true, .. }) => Movement::Fire,
            _ => Movement::Idle,
        };
        if now != s.movement {
            s.movement = now;
            s.frame = 0.0;
        }
        let n = frames(now).max(1.0);
        s.frame = match (now, doing) {
            (Movement::Throw, Doing { throwing: Some(p), .. }) => p.clamp(0.0, 1.0) * (n - 1.0),
            (Movement::Idle | Movement::Fire | Movement::Reload | Movement::Throw, _) => (s.frame + crate::motion::rate(self.motion_clock) * dt) % n,
            _ => {
                let speed = s.velocity[0].hypot(s.velocity[1]) / speed_scale;
                (s.frame + (speed / (animation_pace(now, doing.crouched, doing.leg_wounds > 0) * scale)).clamp(0.5, 3.0) * anim_pace * crate::motion::rate(self.motion_clock) * dt) % n
            }
        };
        (now, s.frame)
    }

    /// How far a player's hips turn as they are seen to move, facing `yaw` (see
    /// `movement::hip_turn`): when walking or running forward or back, and to one side as well
    pub fn hip_turn(&self, slot: usize, yaw: f32) -> f32 {
        let Some(s) = self.players.get(&slot).filter(|s| matches!(s.movement, Movement::Walk | Movement::Run | Movement::Back | Movement::RunBack)) else {
            return 0.0;
        };
        let (ahead, beside) = along(s.velocity, yaw);
        let aside = beside.abs() > ahead.abs() * SIDEWAYS;
        hip_turn(ahead > 0.0, ahead < 0.0, aside && beside < 0.0, aside && beside > 0.0)
    }
}

/// How fast a ground velocity goes ahead and to the right of a player facing `yaw`
fn along(velocity: [f32; 2], yaw: f32) -> (f32, f32) {
    // The camera's Z is the opposite of the map's
    let (f, r) = (forward(yaw, 0.0), right(yaw));
    (velocity[0] * f[0] - velocity[1] * f[2], velocity[0] * r[0] - velocity[1] * r[2])
}

/// The way of walking that matches a ground velocity, for a player facing `yaw` who moves at
/// the paces `pace` gives
fn locomotion(velocity: [f32; 2], yaw: f32, speed_scale: f32, still: f32, pace: impl Fn(Movement) -> f32) -> Movement {
    let speed = velocity[0].hypot(velocity[1]) / speed_scale;
    if speed < still {
        return Movement::Idle;
    }
    let (ahead, beside) = along(velocity, yaw);
    // Faster than halfway from the walking pace to the running one is running. Where the two are one pace (crouched,
    // backwards or to a side) a man is walking: a speed trembling about it must not start the motion over and over.
    let running = |walk: Movement, run: Movement| pace(run) > pace(walk) && speed > (pace(walk) + pace(run)) / 2.0;
    if ahead.abs() >= beside.abs() {
        if ahead < 0.0 {
            if running(Movement::Back, Movement::RunBack) { Movement::RunBack } else { Movement::Back }
        } else if running(Movement::Walk, Movement::Run) {
            Movement::Run
        } else {
            Movement::Walk
        }
    } else {
        match (beside > 0.0, running(Movement::WalkRight, Movement::StrafeRight)) {
            (true, true) => Movement::StrafeRight,
            (true, false) => Movement::WalkRight,
            (false, true) => Movement::StrafeLeft,
            (false, false) => Movement::WalkLeft,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::movement::crouched_speed;

    const DT: f32 = 1.0 / 60.0;

    /// Walk a player for `seconds` along `dir` (a camera-space unit vector) at `speed`, and say
    /// what they ended up doing
    fn watch(yaw: f32, dir: V3, speed: f32, seconds: f32) -> Movement {
        let mut a = Animators::default();
        let mut pos = [0.0; 3];
        let mut last = (Movement::Idle, 0.0);
        for _ in 0..(seconds / DT) as usize {
            pos = [pos[0] + dir[0] * speed * DT, 0.0, pos[2] - dir[2] * speed * DT];
            last = a.update(0, pos, yaw, DT, Doing::default(), |_| 30.0, 1.0, 1.5);
        }
        last.0
    }

    #[test]
    fn hips_turn_toward_a_side_step_taken_going_forward_or_back() {
        use crate::sim::movement::HIP_TURN;
        for yaw in [0.0, 90.0, 200.0] {
            let (f, r) = (forward(yaw, 0.0), right(yaw));
            let turn = |ahead: f32, beside: f32, speed: f32| {
                let dir = [f[0] * ahead + r[0] * beside, 0.0, f[2] * ahead + r[2] * beside];
                let mut a = Animators::default();
                let mut pos = [0.0; 3];
                for _ in 0..60 {
                    pos = [pos[0] + dir[0] * speed * DT, 0.0, pos[2] - dir[2] * speed * DT];
                    a.update(0, pos, yaw, DT, Doing::default(), |_| 30.0, 1.0, 1.5);
                }
                a.hip_turn(0, yaw)
            };
            // Running forward and to the right, as the run and a side step add up
            assert_eq!(turn(0.9, 0.43, 735.0), HIP_TURN, "yaw {yaw}");
            assert_eq!(turn(0.9, -0.43, 735.0), -HIP_TURN, "yaw {yaw}");
            // Backing up to the right leads with the back of the hips, so they turn left
            assert_eq!(turn(-0.74, 0.68, 378.0), -HIP_TURN, "yaw {yaw}");
            assert_eq!(turn(1.0, 0.0, 735.0), 0.0, "yaw {yaw}");
            assert_eq!(turn(0.0, 1.0, 348.0), 0.0, "yaw {yaw}");
        }
    }

    #[test]
    fn a_player_is_animated_by_how_they_are_seen_to_move() {
        for yaw in [0.0, 90.0, 200.0] {
            let (f, r) = (forward(yaw, 0.0), right(yaw));
            let back = f.map(|c| -c);
            assert_eq!(watch(yaw, f, 300.0, 1.0), Movement::Walk, "yaw {yaw}");
            assert_eq!(watch(yaw, f, 494.0, 1.0), Movement::Run, "yaw {yaw}");
            assert_eq!(watch(yaw, back, 139.0, 1.0), Movement::Back, "yaw {yaw}");
            assert_eq!(watch(yaw, back, 296.0, 1.0), Movement::RunBack, "yaw {yaw}");
            assert_eq!(watch(yaw, r, 264.0, 1.0), Movement::StrafeRight, "yaw {yaw}");
            assert_eq!(watch(yaw, r.map(|c| -c), 264.0, 1.0), Movement::StrafeLeft, "yaw {yaw}");
            assert_eq!(watch(yaw, r, 69.0, 1.0), Movement::WalkRight, "yaw {yaw}");
            assert_eq!(watch(yaw, r.map(|c| -c), 69.0, 1.0), Movement::WalkLeft, "yaw {yaw}");
            assert_eq!(watch(yaw, f, 0.0, 1.0), Movement::Idle, "yaw {yaw}");
        }
    }

    #[test]
    fn standing_players_show_what_they_are_doing() {
        let mut a = Animators::default();
        let still = |a: &mut Animators, doing| a.update(1, [5.0, 0.0, 5.0], 0.0, DT, doing, |_| 30.0, 1.0, 1.5);
        assert_eq!(still(&mut a, Doing { firing: true, ..Doing::default() }).0, Movement::Fire);
        let reloading = Some(Reloading { progress: 0.5, empty: false, own_pace: false, shell: false });
        assert_eq!(still(&mut a, Doing { reloading, ..Doing::default() }).0, Movement::Reload);
        assert_eq!(still(&mut a, Doing { reloading, throwing: Some(1.0), firing: true, ..Doing::default() }).0, Movement::Throw);
        assert_eq!(still(&mut a, Doing::default()).0, Movement::Idle);
    }

    #[test]
    fn a_crouched_player_is_seen_to_run_at_a_crouched_run() {
        let f = forward(0.0, 0.0);
        let mut a = Animators::default();
        let crouched = Doing { crouched: true, ..Doing::default() };
        let mut pos = [0.0; 3];
        let mut seen = Movement::Idle;
        let speed = crouched_speed(Movement::Run);
        for _ in 0..60 {
            pos = [pos[0] + f[0] * speed * DT, 0.0, pos[2] - f[2] * speed * DT];
            seen = a.update(0, pos, 0.0, DT, crouched, |_| 30.0, 1.0, 1.5).0;
        }
        // Standing, that pace would be a walk
        assert_eq!(seen, Movement::Run);
    }

    #[test]
    fn a_limping_player_is_seen_to_run_at_the_slower_wounded_run() {
        let f = forward(0.0, 0.0);
        let limp = Doing { leg_wounds: 1, wounds: 1, ..Doing::default() };
        let speed = crate::sim::movement::pace(Movement::Run, false, 1, 1);
        let mut a = Animators::default();
        let mut pos = [0.0; 3];
        let mut seen = Movement::Idle;
        for _ in 0..60 {
            pos = [pos[0] + f[0] * speed * DT, 0.0, pos[2] - f[2] * speed * DT];
            seen = a.update(0, pos, 0.0, DT, limp, |_| 30.0, 1.0, 1.5).0;
        }
        assert_eq!(seen, Movement::Run);
        // Healthy, that pace would be a walk
        assert_eq!(watch(0.0, f, speed, 1.0), Movement::Walk);
    }

    #[test]
    fn being_put_somewhere_else_is_not_running() {
        let mut a = Animators::default();
        a.update(2, [0.0; 3], 0.0, DT, Doing::default(), |_| 30.0, 1.0, 1.5);
        let (m, _) = a.update(2, [3000.0, 0.0, 0.0], 0.0, DT, Doing::default(), |_| 30.0, 1.0, 1.5);
        assert_eq!(m, Movement::Idle);
    }

    /// Every way a man can be going, at the pace `doing` gives it
    const GOING: [(Movement, f32, f32); 8] = [
        (Movement::Walk, 1.0, 0.0),
        (Movement::Run, 1.0, 0.0),
        (Movement::Back, -1.0, 0.0),
        (Movement::RunBack, -1.0, 0.0),
        (Movement::WalkLeft, 0.0, -1.0),
        (Movement::StrafeLeft, 0.0, -1.0),
        (Movement::WalkRight, 0.0, 1.0),
        (Movement::StrafeRight, 0.0, 1.0),
    ];

    #[test]
    fn a_man_at_any_pace_he_can_go_at_has_a_moving_motion() {
        // Unhurt and unladen, and as slow as load, wounds and tiredness can make him
        let healthy = Doing::default();
        let worst = Doing { load: Some(1000), wounds: 3, leg_wounds: 1, fatigued: true, ..Doing::default() };
        for doing in [healthy, worst] {
            for doing in [doing, Doing { crouched: true, ..doing }] {
                for (m, ahead, beside) in GOING {
                    let speed = ground_pace(m, doing.crouched, doing.load, doing.wounds, doing.leg_wounds, doing.fatigued);
                    // Far from the map's origin, where a position's last bit is coarse
                    let start = [9000.0, 0.0, -9000.0];
                    for yaw in [0.0, 37.0] {
                        let (f, r) = (forward(yaw, 0.0), right(yaw));
                        let dir = [f[0] * ahead + r[0] * beside, 0.0, f[2] * ahead + r[2] * beside];
                        let mut a = Animators::default();
                        let mut pos = start;
                        let mut frames = Vec::new();
                        for _ in 0..90 {
                            pos = [pos[0] + dir[0] * speed * DT, 0.0, pos[2] - dir[2] * speed * DT];
                            frames.push(a.update(0, pos, yaw, DT, doing, |_| 1000.0, 1.0, 1.0));
                        }
                        let last = &frames[30..];
                        let what = format!("{m:?} at {speed} crouched {} yaw {yaw} wounds {}: {:?}", doing.crouched, doing.wounds, last[last.len() - 1]);
                        assert!(last.iter().all(|&(m, _)| !matches!(m, Movement::Idle)), "{what}");
                        // and the motion runs on, not started over again and again
                        assert!(last.windows(2).all(|w| w[1].1 > w[0].1), "{what}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_man_standing_where_he_is_stays_idle_though_his_place_trembles() {
        for doing in [Doing::default(), Doing { crouched: true, load: Some(1000), wounds: 3, leg_wounds: 1, fatigued: true, ..Doing::default() }] {
            let mut a = Animators::default();
            for i in 0..200 {
                let jitter = if i % 2 == 0 { 0.2 } else { -0.2 };
                // turning on the spot all the while
                let (m, _) = a.update(0, [9000.0 + jitter, 0.0, -9000.0 - jitter], i as f32 * 3.0, DT, doing, |_| 30.0, 1.0, 1.0);
                assert_eq!(m, Movement::Idle, "step {i}");
            }
        }
    }
}
