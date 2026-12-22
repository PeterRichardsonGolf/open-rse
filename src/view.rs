use rogue_reborn::concussion::Concussion;
use rogue_reborn::{sim, sound};
use rogue_reborn::net::animation::{Animators, Doing};
use rogue_reborn::cam3p;
use rogue_reborn::net::watch::{THIRD_BACK, third_person, third_person_rise};
use rogue_reborn::net::client::{Frame, Status};
use rogue_reborn::net::watch::{Pose, Watch, WatchContext, WatchMode};
use rogue_reborn::sim::movement::Movement;
use crate::audio::Audio;
use crate::camera::Camera;
use crate::session::Session;
use crate::state::{Timing, Toggles};

// The player's own point of view: the camera and the body it follows, what the keys and the
// mouse hold, and what the player's senses go through (a blast, a death, watching others)
pub struct PlayerView {
    pub camera: Camera,
    // The view's height over the feet, which eases down and up as the player crouches and stands
    pub eye_now: f32,
    // Whose eyes `eye_now` is for: a man taken over starts at his own height, with no glide from the last one's
    pub eye_for: Option<usize>,
    // Left Ctrl switches between standing and crouched
    pub crouch_wanted: bool,
    pub movement: Movement,
    pub player_frame: f32,
    pub player_hip_turn: f32,
    // Where the player stood a tick ago, to draw between ticks
    pub prev_feet: [f32; 3],
    pub was_free: bool,
    // A blast leaves the player shaken (the view), dazzled (a white veil) and deafened (muffled sound)
    pub shake: f32,
    pub veil: f32,
    // ...and a flashbang looked at darkens the view for `flash` seconds, which began `flash_age` ago
    pub flash: f32,
    pub flash_age: f32,
    // ...and a flash not looked at only washes the view for a moment: seconds since
    pub wash_age: f32,
    // ...and where a flash looked at went off, yet to be placed on the screen, then the afterimage
    // it leaves (see flash.rs)
    pub flash_blast: Option<[f32; 3]>,
    // ...and the whole view white for this many seconds more, after any flash (see flash.rs)
    pub white_left: f32,
    // How far night vision has faded in (0 to 1, see `gadget::night_fade_step`)
    pub night_fade: f32,
    pub afterimage: Option<rogue_reborn::flash::Afterimage>,
    pub deaf: f32,
    // ...and what they hear is dull: how much, and seconds since it began (see `sound::stunned_after`)
    pub stun: (f32, f32),
    // ...and flinches, and sees a grey tunnel for a moment
    pub concussion: Concussion,
    pub hit_marker_until: f32,
    // How this player died: by whom, and where they were looking before
    pub killed_by: Option<Option<usize>>,
    pub alive_look: Option<(f32, f32)>,
    // Where the player looked when their operative went down in a game of their own: the view is
    // held there until someone takes over
    pub down_look: Option<(f32, f32)>,
    // Dead in a round: whom the player watches (see net::watch), the keys pressed for it, whom
    // the camera is on and the room they were in last, and the eye height eased between the
    // watched one's stances
    pub watch: Watch,
    pub watch_next: bool,
    pub watch_previous: bool,
    pub watch_mode: bool,
    // The observer key was pressed and took: whether the player watches now
    pub observer_toggled: Option<bool>,
    pub camera_on: Option<usize>,
    pub camera_room: Option<usize>,
    // The .sht area the viewed man is followed in, with where his feet were (`Sht::follow_area`)
    pub view_area: Option<((usize, usize), [f32; 3])>,
    // How far the player has come to aiming, 0 to 1 (see fov.rs): +walk held brings it up
    pub aim: f32,
    // Under modern handling the transition that moves `aim` (it ends with the optic's move: `fov::AimMotion`)
    pub aim_motion: rogue_reborn::fov::AimMotion,
    // The view watches a man (the observer view): set each frame, read by the mouse and the camera
    pub watching: bool,
    pub watch_eye: Option<(Option<usize>, f32)>,
}

impl PlayerView {
    pub fn new(camera: Camera, eye_height: f32, feet: [f32; 3]) -> PlayerView {
        PlayerView {
            camera,
            eye_now: eye_height,
            eye_for: None,
            crouch_wanted: false,
            movement: Movement::Idle,
            player_frame: 0.0,
            player_hip_turn: 0.0,
            prev_feet: feet,
            was_free: false,
            shake: 0.0,
            veil: 0.0,
            flash: 0.0,
            flash_age: 0.0,
            wash_age: f32::MAX,
            flash_blast: None,
            white_left: 0.0,
            night_fade: 0.0,
            afterimage: None,
            deaf: 0.0,
            stun: (0.0, f32::MAX),
            concussion: Concussion::default(),
            hit_marker_until: 0.0,
            killed_by: None,
            alive_look: None,
            down_look: None,
            watch: Watch::default(),
            watch_next: false,
            watch_previous: false,
            watch_mode: false,
            observer_toggled: None,
            camera_on: None,
            camera_room: None,
            view_area: None,
            aim: 0.0,
            aim_motion: Default::default(),
            watching: false,
            watch_eye: None,
        }
    }
}

impl PlayerView {
    // The player takes over the operative in `to`: the view looks where
    // they look, from where they stand, in their stance, and what the old one's animation and
    // aim were is let go
    pub fn follow(&mut self, sim: &sim::Sim, to: usize) {
        let p = &sim.players[to];
        (self.camera.yaw, self.camera.pitch) = sim::Input { yaw: p.look.0, pitch: p.look.1, ..sim::Input::default() }.look();
        self.prev_feet = p.player.pos;
        self.crouch_wanted = p.player.crouched;
        self.movement = Movement::Idle;
        self.player_frame = 0.0;
        self.player_hip_turn = 0.0;
        self.aim = 0.0;
        self.aim_motion = Default::default();
        self.alive_look = None;
        self.down_look = None;
        self.killed_by = None;
    }
}

// What the view reads besides the structs: the game, the player's slot and the frame's time
pub struct ViewPass<'a> {
    pub sim: &'a sim::Sim,
    pub me: usize,
    pub game_time: f32,
    pub step_dt: f32,
    pub eye_height: f32,
    pub crouch_eye_height: f32,
    pub team_game: bool,
}

// Where the camera is and whom it is on this frame
pub struct Watched {
    pub watch_pose: Option<Pose>,
    pub watched_body: Option<usize>,
    // Where the camera's rooms are taken from
    pub camera_feet: [f32; 3],
}

impl PlayerView {
    // A man taken over starts at his own eye height, not gliding from the last one's
    pub fn settle_eye(&mut self, me: usize, target: f32) {
        if self.eye_for.replace(me) != Some(me) {
            self.eye_now = target;
        }
    }

    // Puts the camera at the player's eyes and returns where the player's feet are drawn
    pub fn eyes(&mut self, pass: &ViewPass, toggles: &Toggles, timing: &Timing) -> [f32; 3] {
        let ViewPass { sim, me, step_dt, eye_height, crouch_eye_height, .. } = *pass;
        // The view is at the player's eyes, between where they were a tick ago and now
        if toggles.first_person {
            let alpha = if timing.fixed_step { 1.0 } else { (timing.tick_budget / sim::TICK).clamp(0.0, 1.0) };
            let (a, b) = (self.prev_feet, sim.players[me].player.pos);
            let feet = [a[0] * (1.0 - alpha) + b[0] * alpha, a[1] * (1.0 - alpha) + b[1] * alpha, a[2] * (1.0 - alpha) + b[2] * alpha];
            let eye_target = if sim.players[me].player.crouched { crouch_eye_height } else { eye_height };
            self.settle_eye(me, eye_target);
            self.eye_now += (eye_target - self.eye_now) * (1.0 - (-step_dt * 15.0).exp());
            let peek = sim.peek_offset(me);
            self.camera.position = [feet[0] + peek[0], feet[1] + self.eye_now + peek[1], -(feet[2] + peek[2])];
            feet
        } else {
            sim.players[me].player.pos
        }
    }

    // Dead on a server the view sinks and turns, and in a round it is a teammate's
    pub fn dead_and_watching(&mut self, pass: &ViewPass, session: &Session, toggles: &Toggles, frame: &Option<Frame>) -> Watched {
        let ViewPass { sim, me, game_time, step_dt, team_game, .. } = *pass;
        // Dead on a server: the view sinks to the floor and turns to whoever did it, and is given
        // back the way it was when the player comes back
        match session.net.as_ref().and_then(|_| sim.players[me].respawn_at) {
            Some(until) if toggles.first_person => {
                let (yaw0, pitch0) = *self.alive_look.get_or_insert((self.camera.yaw, self.camera.pitch));
                let fall = ((game_time - (until - sim::RESPAWN_SECONDS)) / 0.6).clamp(0.0, 1.0);
                self.camera.position[1] -= (self.eye_now - 25.0) * fall * fall * (3.0 - 2.0 * fall);
                let (want_yaw, want_pitch) = match self.killed_by.flatten().filter(|&k| k != me && sim.players[k].active) {
                    Some(k) => {
                        let t = sim.players[k].player.pos;
                        let d = [t[0] - self.camera.position[0], t[1] + 100.0 - self.camera.position[1], -t[2] - self.camera.position[2]];
                        let flat = d[0].hypot(d[2]);
                        ((-d[0]).atan2(-d[2]).to_degrees(), d[1].atan2(flat).to_degrees())
                    }
                    None => (yaw0, pitch0),
                };
                let k = 1.0 - (-5.0 * step_dt).exp();
                self.camera.yaw += ((want_yaw - self.camera.yaw + 540.0).rem_euclid(360.0) - 180.0) * k;
                self.camera.pitch += (want_pitch - self.camera.pitch) * k;
            }
            Some(_) => {}
            None => {
                if let Some((yaw, pitch)) = self.alive_look.take() {
                    (self.camera.yaw, self.camera.pitch) = (yaw, pitch);
                }
                self.killed_by = None;
            }
        }

        // Dead in a round, the view is a teammate's (see net::watch)
        let watch_pose = match (&session.net, frame) {
            (Some((client, _)), Some(f)) => {
                let cx = WatchContext { sim: sim, frame: f, me, round: client.round, team_game, connected: client.status == Status::Connected };
                self.watch.update(&cx);
                if std::mem::take(&mut self.watch_next) {
                    self.watch.next(&cx);
                }
                if std::mem::take(&mut self.watch_previous) {
                    self.watch.previous(&cx);
                }
                if std::mem::take(&mut self.watch_mode) {
                    self.watch.toggle_mode();
                }
                self.watch.camera(&cx)
            }
            _ => None,
        };
        match watch_pose {
            Some(pose) => {
                // Through their eyes the height eases as they crouch and stand, as the player's
                // own does, and starts afresh with each one watched
                let target = self.watch.target().filter(|_| self.watch.mode == WatchMode::Eyes);
                let y = match self.watch_eye {
                    Some((t, y)) if t == target && target.is_some() => y + (pose.eye[1] - y) * (1.0 - (-step_dt * 15.0).exp()),
                    _ => pose.eye[1],
                };
                self.watch_eye = Some((target, y));
                self.camera.position = [pose.eye[0], y, -pose.eye[2]];
                (self.camera.yaw, self.camera.pitch) = (pose.yaw, pose.pitch);
            }
            None => self.watch_eye = None,
        }
        let watched_body = self.watch.target().filter(|_| watch_pose.is_some() && self.watch.mode == WatchMode::Eyes);
        // Dead, the view is drawn from the rooms of whoever the camera is on, the one watched (or
        // last watched, while their view is held) or the player's own body, where they stand
        let (on, camera_feet) = watch_pose.and(self.watch.standing()).unwrap_or((me, sim.players[me].player.pos));
        if self.camera_on != Some(on) {
            (self.camera_on, self.camera_room) = (Some(on), None);
        }
        Watched { watch_pose, watched_body, camera_feet }
    }

    /// How white the view is: a blast's veil
    pub fn whiteout(&self) -> f32 {
        self.veil
    }

    /// How dark the view is after a flashbang looked at (0 to 1)
    pub fn flash_dark(&self) -> f32 {
        rogue_reborn::flash::dark(self.flash, self.flash_age)
    }

    /// Whether a flash has the view all white now
    pub fn flash_white(&self) -> bool {
        self.white_left > 0.0
    }

    /// How white the view is from a flashbang that was not looked at (0 to 1)
    pub fn flash_wash(&self) -> f32 {
        rogue_reborn::flash::wash(self.wash_age)
    }

    /// A flashbang goes off in the player's face: `whiteout` seconds of dark if it was looked at
    /// with nothing in between (0 if not), where it was, and whether it went off in sight. As in the
    /// original, only a flash looked at with nothing in the way leaves an afterimage. Ours (the setting
    /// `flash_wash`): the dark of one looked at, and the short wash of one in sight but not looked
    /// at; one out of sight (behind a wall, in another room) leaves the view alone. Whatever is
    /// already running is kept if it lasts longer: a weak or second flash does not start the old
    /// one over.
    pub fn flashed(&mut self, seconds: f32, whiteout: f32, point: [f32; 3], in_sight: bool) {
        // Any flash that blinds the player whites the whole view out first, as the original's does;
        // one that gave only the afterimage (`seconds` none) does not
        if seconds > 0.0 {
            self.white_left = rogue_reborn::flash::WHITE_SECONDS;
        }
        if whiteout > 0.0 {
            // Seen: the dark belongs to whichever flash ends later
            if whiteout > (self.flash - self.flash_age).max(0.0) {
                self.flash = whiteout;
                self.flash_age = 0.0;
            }
            // ...and it leaves its afterimage
            self.flash_blast = Some(point);
        } else if in_sight {
            // Not looked at: a short wash, which ends later than any wash it finds running
            self.wash_age = 0.0;
        }
    }

    /// Puts a blast waiting to be placed on the screen there, as the view the world is drawn from
    /// looks now (the camera: eased eye height and peeking included); one that would be gone
    /// before the afterimage already on the screen is left alone.
    pub fn place_flash(&mut self, half_tan_y: f32, aspect: f32) {
        use rogue_reborn::flash::Afterimage;
        if let Some(blast) = self.flash_blast.take() {
            let eye = [self.camera.position[0], self.camera.position[1], -self.camera.position[2]];
            let view = rogue_reborn::hud_layout::view_vector(eye, self.camera.yaw, self.camera.pitch, blast);
            // One that cannot be placed on the screen leaves the afterimage already there alone
            let kept = self.afterimage.map_or(0.0, |a| a.delay.max(0.0) + a.seconds - a.age);
            if let Some(a) = Afterimage::project(view, half_tan_y, aspect).filter(|a| a.delay + a.seconds >= kept) {
                self.afterimage = Some(a);
            }
        }
    }

    /// Forgets what a flashbang left on the view (the player died, or is watching another's)
    pub fn clear_flash(&mut self) {
        self.flash = 0.0;
        self.wash_age = f32::MAX;
        self.flash_blast = None;
        self.white_left = 0.0;
        self.afterimage = None;
    }

    /// A flashbang's marks on the view go on `step_dt` seconds
    pub fn fade_flash(&mut self, step_dt: f32) {
        self.white_left = (self.white_left - step_dt).max(0.0);
        self.flash_age += step_dt;
        if self.flash_age >= self.flash {
            self.flash = 0.0;
        }
        self.wash_age += step_dt;
        if let Some(a) = self.afterimage.as_mut() {
            if !a.update(step_dt) {
                self.afterimage = None;
            }
        }
    }

    pub fn fade_blast(&mut self, audio: &mut Audio, step_dt: f32) {
        // A blast leaves the view shaken and whited out, and the sound muffled, for a while
        self.shake = (self.shake - 9.0 * step_dt).max(0.0);
        self.veil = (self.veil - 5.0 * step_dt).max(0.0);
        self.fade_flash(step_dt);
        self.deaf = (self.deaf - 0.2 * step_dt).max(0.0);
        self.concussion.update(step_dt);
        if let Some(snd) = audio.sound.as_mut() {
            snd.master = audio.master_volume * (1.0 - 0.5 * self.deaf.min(1.0));
            self.stun.1 += step_dt;
            snd.set_muffle(sound::stunned_after(self.stun.0, self.stun.1));
        }
    }
}

/// Where the third-person view puts the camera: the original's (`watch::third_person`) from the
/// eyes and heading, 200 back and 100 up plus its rise, stopped 35 short of the level; turned
/// round the man by the orbit setting. `advance`: this is the frame's own call, which moves the
/// rise on a frame (the original moves it per frame); other calls in the frame read it.
pub fn third_person_pose(sim: &sim::Sim, camera: &Camera, toggles: &Toggles, view_dist: Option<f32>, advance: bool) -> Pose {
    let eye = [camera.position[0], camera.position[1], -camera.position[2]];
    if toggles.cam3p_active {
        let frame = CAM3P.with(|f| f.get());
        let orbit = if frame.watching { toggles.orbit } else { (0.0, 0.0) };
        return cam3p::place(sim, eye, camera.yaw, camera.pitch, orbit, &cam3p_params(toggles), &frame.state, frame.aim).0;
    }
    let rise = THIRD_RISE.with(|r| r.get());
    let (mut pose, target) = third_person(sim, eye, camera.yaw + toggles.orbit.0, camera.pitch, view_dist.unwrap_or(THIRD_BACK), rise);
    pose.pitch = (pose.pitch + toggles.orbit.1).clamp(-89.0, 89.0);
    if advance {
        THIRD_RISE.with(|r| r.set(third_person_rise(rise, target)));
    }
    pose
}

thread_local! {
    /// The third-person camera's rise now (see `third_person_pose`)
    static THIRD_RISE: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// The over-the-shoulder camera's own state (see `cam3p_step`)
    static CAM3P: std::cell::Cell<Cam3pFrame> = const { std::cell::Cell::new(Cam3pFrame { state: cam3p::State::new(), aim: 0.0, watching: false }) };
}

/// What the over-the-shoulder camera carries from frame to frame, and what it was told this frame
#[derive(Clone, Copy)]
struct Cam3pFrame {
    state: cam3p::State,
    /// How far the gun is raised, 0 to 1
    aim: f32,
    /// Whether the view is watching a man (his team's observer view): the mouse orbits it then
    watching: bool,
}

/// The over-the-shoulder camera's tuning, from the settings
pub fn cam3p_params(toggles: &Toggles) -> cam3p::Params {
    cam3p::Params { back: toggles.cam3p_back.max(30.0), up: toggles.cam3p_up, side: toggles.cam3p_side }
}

/// One frame of the over-the-shoulder camera for the man `slot` (the player's own, one taken
/// over, or one watched: the camera is the same for each): the shoulder swap moves, the wall's
/// pull-in follows, and the aim and the watching are noted for the frame's draws. Called once a frame.
pub fn cam3p_step(sim: &sim::Sim, camera: &Camera, toggles: &Toggles, slot: usize, aim: f32, watching: bool, dt: f32) {
    let head = [camera.position[0], camera.position[1], -camera.position[2]];
    let mut frame = CAM3P.with(|f| f.get());
    let side = cam3p::side_wanted(sim.players[slot].peek.map(|k| k.right), toggles.cam3p_left);
    let orbit = if watching { toggles.orbit } else { (0.0, 0.0) };
    let (_, reach) = cam3p::place(sim, head, camera.yaw, camera.pitch, orbit, &cam3p_params(toggles), &frame.state, aim);
    frame.state.step(dt, side, reach);
    frame.aim = aim;
    frame.watching = watching;
    CAM3P.with(|f| f.set(frame));
}

/// What the man aims at while the over-the-shoulder camera is on: his head's aim to the point the
/// view's middle rests on (see `cam3p::man_aim`), and noted for the crosshair's blocked look
pub fn cam3p_man_aim(sim: &sim::Sim, camera: &Camera, toggles: &Toggles) -> cam3p::Aim {
    let head = [camera.position[0], camera.position[1], -camera.position[2]];
    let mut frame = CAM3P.with(|f| f.get());
    let (pose, _) = cam3p::place(sim, head, camera.yaw, camera.pitch, (0.0, 0.0), &cam3p_params(toggles), &frame.state, frame.aim);
    let aim = cam3p::man_aim(sim, head, pose.eye, camera.yaw, camera.pitch);
    frame.state.blocked = aim.blocked;
    CAM3P.with(|f| f.set(frame));
    aim
}

/// Whether the crosshair shows that the head cannot reach the point the view's middle rests on
pub fn cam3p_blocked() -> bool {
    CAM3P.with(|f| f.get().state.blocked)
}

/// How far the point the watched operative aims at (where his gun's line meets the level, or far
/// down it) is from the middle of the 3D view `view`, in pixels right and up: the original's
/// reticle follows his aim, not the middle of the screen. `camera` is his eye and heading; the
/// view is drawn from `third_person_pose`. None when the point is behind the view.
pub fn watched_aim_shift(sim: &sim::Sim, camera: &Camera, toggles: &Toggles, view_dist: Option<f32>, view: [i32; 4], fov: f32) -> Option<[f32; 2]> {
    let eye = [camera.position[0], camera.position[1], -camera.position[2]];
    let ahead = sim::movement::forward(camera.yaw, camera.pitch);
    let dir = [ahead[0], ahead[1], -ahead[2]];
    let far = sim.world.raycast(eye, dir, AIM_REACH).unwrap_or(AIM_REACH);
    let point = [eye[0] + dir[0] * far, eye[1] + dir[1] * far, eye[2] + dir[2] * far];
    let seen = third_person_pose(sim, camera, toggles, view_dist, false);
    let (half_tan, aspect) = rogue_reborn::viewport::projection(view, fov);
    let ndc = rogue_reborn::hud_layout::project(seen.eye, seen.yaw, seen.pitch, point, half_tan, aspect)?;
    let at = rogue_reborn::viewport::ndc_to_window(view, ndc);
    let middle = [view[0] as f32 + view[2] as f32 / 2.0, view[1] as f32 + view[3] as f32 / 2.0];
    Some([at[0] - middle[0], middle[1] - at[1]])
}

/// Whether the reticle is drawn where the aim's line ends, not at the middle of the view: in the
/// third-person view of the man watched or of the player's own, whose shots fly from the head
/// along the aim, not from the camera behind him (first person: the aim is the view's middle)
pub fn reticle_follows_aim(toggles: &Toggles, observing: bool) -> bool {
    // The over-the-shoulder camera's own man aims at the view's middle: the crosshair stays there
    toggles.third_person && (observing || toggles.first_person) && !(toggles.cam3p_active && !observing)
}

/// How far down the watched operative's aim the point is looked for
const AIM_REACH: f32 = 20000.0;

/// Whether a way of moving is the body walking, running or stepping aside (it makes footsteps)
pub fn walks(m: Movement) -> bool {
    !matches!(m, Movement::Idle | Movement::Fire | Movement::Reload | Movement::Throw)
}

/// What the body of the operative watched (`slot`, the AI's while the player observes) is doing
/// now: its movement, the frame of it and how far the hips turn. The player's keys do not drive
/// that body, so its walk is told from how it is seen to move, as another player's is (see
/// `net::animation`); `frames` says how long a movement lasts, crouched or limping or not.
pub fn watched_motion(anim: &mut Animators, sim: &sim::Sim, slot: usize, dt: f32, game_time: f32, frames: impl Fn(Movement, bool, bool) -> f32, speed_scale: f32, anim_pace: f32) -> (Movement, f32, f32) {
    let p = &sim.players[slot];
    let yaw = sim::dequantize(p.look.0);
    let doing = Doing {
        throwing: p.throw.map(|t| (game_time - t.start) / sim::THROW_SECONDS),
        reloading: p.reloading(game_time),
        firing: (p.gun_trigger && p.ammo > 0) || sim.zoom_shouldered(slot),
        crouched: p.player.crouched,
        wounds: p.wounds,
        leg_wounds: p.leg_wounds,
    };
    let limp = p.leg_wounds > 0;
    let (movement, frame) = anim.update(slot, p.player.pos, yaw, dt, doing, |m| frames(m, doing.crouched, limp), speed_scale, anim_pace);
    (movement, frame, anim.hip_turn(slot, yaw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Args;

    fn view() -> PlayerView {
        let mut v = PlayerView::new(Camera::new(), 170.0, [0.0; 3]);
        // Looking along the map's +z from the origin: the camera's z is flipped
        v.camera.position = [0.0, 170.0, 0.0];
        v.camera.yaw = 180.0;
        v.camera.pitch = 0.0;
        v
    }

    // Taking over another man lets go of the aim in flight too: the new man starts from none, not from the old one's blend
    #[test]
    fn taking_over_another_man_resets_the_aim_transition_review() {
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        sim.add_player([0.0, 0.0, -350.0]);
        let mut v = view();
        for _ in 0..5 {
            v.aim = v.aim_motion.step(1.0 / 60.0, true, 0.15, 0.0);
        }
        assert!(v.aim > 0.0 && v.aim < 1.0, "in flight: {}", v.aim);
        v.follow(&sim, 0);
        assert_eq!(v.aim, 0.0);
        assert_eq!(v.aim_motion, rogue_reborn::fov::AimMotion::default());
        let next = v.aim_motion.step(1.0 / 60.0, true, 0.15, 0.0);
        assert!(next < 0.2, "the new man starts at the start: {next}");
    }

    #[test]
    fn with_the_setting_off_the_camera_is_the_originals() {
        let sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut camera = Camera::new();
        camera.position = [0.0, 165.0, 0.0];
        camera.yaw = 0.0;
        let own = third_person_pose(&sim, &camera, &toggles, None, false);
        let (original, _) = third_person(&sim, [0.0, 165.0, 0.0], 0.0, 0.0, THIRD_BACK, 0.0);
        assert_eq!((own.eye, own.yaw, own.pitch), (original.eye, original.yaw, original.pitch));
        // On, and used: the camera sits off to a shoulder
        toggles.cam3p_modern = true;
        toggles.cam3p_active = cam3p::active(toggles.cam3p_modern, None);
        let modern = third_person_pose(&sim, &camera, &toggles, None, false);
        assert!(modern.eye != original.eye && modern.eye[0].abs() > 1.0, "{:?}", modern.eye);
        // The host does not allow it: the older camera again
        toggles.cam3p_active = cam3p::active(toggles.cam3p_modern, Some(false));
        assert_eq!(third_person_pose(&sim, &camera, &toggles, None, false).eye, original.eye);
    }

    #[test]
    fn the_reticle_follows_the_aim_in_every_third_person_view_and_not_in_first_person() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        toggles.first_person = true;
        toggles.third_person = false;
        assert!(!reticle_follows_aim(&toggles, false) && !reticle_follows_aim(&toggles, true));
        toggles.third_person = true;
        assert!(reticle_follows_aim(&toggles, false), "the player's own third person");
        assert!(reticle_follows_aim(&toggles, true), "watching");
        // Over the shoulder, his own man aims at the view middle, so the crosshair stays there; a watched man's follows his aim
        toggles.cam3p_active = true;
        assert!(!reticle_follows_aim(&toggles, false) && reticle_follows_aim(&toggles, true));
    }

    #[test]
    fn a_blast_ahead_is_placed_once_from_the_camera_and_forgotten_when_the_view_is_not_the_players() {
        let mut v = view();
        v.flash_blast = Some([0.0, 170.0, -500.0]);
        v.place_flash(0.75, 4.0 / 3.0);
        let a = v.afterimage.expect("in front of the camera");
        assert!((a.at[0] - 0.5).abs() < 1e-3 && (a.at[1] - 0.5).abs() < 1e-3, "{a:?}");
        assert!(v.flash_blast.is_none());
        v.flash = 6.0;
        v.wash_age = 0.0;
        v.clear_flash();
        assert!(v.afterimage.is_none() && v.flash_dark() == 0.0 && v.flash_wash() == 0.0);
        // Behind the camera it leaves none
        v.flash_blast = Some([0.0, 170.0, 500.0]);
        v.place_flash(0.75, 4.0 / 3.0);
        assert!(v.afterimage.is_none());
    }

    #[test]
    fn a_second_flash_never_shortens_what_the_first_left() {
        let left = |v: &PlayerView| v.flash - v.flash_age;
        let ahead = [0.0, 170.0, -500.0];
        // Strong, then weak: the strong one's dark runs on
        let mut v = view();
        v.flashed(6.0, 6.0, ahead, true);
        v.flash_age += 2.0;
        v.flashed(6.0, 1.0, ahead, true);
        assert!((left(&v) - 4.0).abs() < 1e-4, "{}", left(&v));
        // ...and one that was not looked at at all
        v.flashed(6.0, 0.0, ahead, true);
        assert!((left(&v) - 4.0).abs() < 1e-4);
        // Weak, then strong: the strong one takes over
        let mut v = view();
        v.flashed(6.0, 1.0, ahead, true);
        v.flash_age += 0.5;
        v.flashed(6.0, 6.0, ahead, true);
        assert!((left(&v) - 6.0).abs() < 1e-4);
        // A flash off the screen leaves the first one's afterimage
        let mut v = view();
        v.flashed(6.0, 6.0, ahead, true);
        v.place_flash(0.75, 4.0 / 3.0);
        let first = v.afterimage.unwrap();
        v.flashed(6.0, 1.0, [500.0, 170.0, 0.0], true);
        v.place_flash(0.75, 4.0 / 3.0);
        v.flash_age += 6.0;
        v.flashed(6.0, 6.0, [0.0, 170.0, 500.0], true);
        v.place_flash(0.75, 4.0 / 3.0);
        assert_eq!(v.afterimage, Some(first));
    }

    // The original shows the afterimage only for a flash looked at with nothing in the way, and
    // then always for 30 s
    #[test]
    fn only_a_flash_looked_at_leaves_an_afterimage_and_it_lasts_30_seconds() {
        let ahead = [0.0, 170.0, -500.0];
        let mut v = view();
        v.flashed(6.0, 6.0, ahead, true);
        v.place_flash(0.75, 4.0 / 3.0);
        assert_eq!(v.afterimage.unwrap().seconds, 30.0);
        // Not looked at, though on the screen: no afterimage at all
        let mut v = view();
        v.flashed(6.0, 0.0, ahead, true);
        v.place_flash(0.75, 4.0 / 3.0);
        assert!(v.afterimage.is_none() && v.flash_blast.is_none());
        // ...and it leaves the one already there alone
        v.flashed(6.0, 6.0, ahead, true);
        v.place_flash(0.75, 4.0 / 3.0);
        let first = v.afterimage.unwrap();
        v.flashed(6.0, 0.0, [100.0, 170.0, -500.0], true);
        v.place_flash(0.75, 4.0 / 3.0);
        assert_eq!(v.afterimage, Some(first));
    }

    // The original whites the whole view out for a tenth of a second after any flash that reaches
    // the player, looked at or not, in sight or not; the afterimage shows when it ends
    #[test]
    fn any_flash_whites_the_view_out_for_a_tenth_of_a_second() {
        let ahead = [0.0, 170.0, -500.0];
        for (whiteout, in_sight) in [(6.0, true), (0.0, true), (0.0, false)] {
            let mut v = view();
            v.flashed(6.0, whiteout, ahead, in_sight);
            assert!(v.flash_white(), "{whiteout} {in_sight}");
            v.fade_flash(0.09);
            assert!(v.flash_white());
            v.fade_flash(0.02);
            assert!(!v.flash_white());
        }
    }

    // Ours (the setting `flash_wash`): the pale wash of a flash not looked at shows only when it went
    // off in sight; one in another room, or behind a wall, leaves the view as it is
    #[test]
    fn the_wash_of_a_flash_not_looked_at_needs_it_in_sight() {
        let ahead = [0.0, 170.0, -500.0];
        let mut v = view();
        v.flashed(6.0, 0.0, ahead, true);
        assert!(v.flash_wash() > 0.0);
        let mut v = view();
        v.flashed(6.0, 0.0, ahead, false);
        assert_eq!(v.flash_wash(), 0.0);
    }

    #[test]
    fn a_man_taken_over_starts_at_his_own_eye_height_with_no_glide() {
        // Owner's observation of the original, 2026-12-12: the man is played at once, as the AI left him
        let mut v = view();
        v.settle_eye(1, 170.0);
        v.eye_now = 100.0;
        v.settle_eye(1, 170.0);
        assert_eq!(v.eye_now, 100.0, "the same man glides as he stands or crouches");
        v.settle_eye(2, 170.0);
        assert_eq!(v.eye_now, 170.0);
    }

    #[test]
    fn the_operative_watched_walks_by_how_it_is_seen_to_move_not_by_the_players_keys() {
        use rogue_reborn::net::lab::demo_setup;
        use rogue_reborn::net::setup::build_sim;
        let mut sim = build_sim(&demo_setup()).unwrap();
        let slot = sim.add_player([0.0, 0.0, 0.0]).unwrap();
        let frames = |_: Movement, _: bool, _: bool| 30.0;
        let mut anim = Animators::default();
        // Standing, it idles
        let (m, _, _) = watched_motion(&mut anim, &sim, slot, 0.03, 0.0, frames, 1.0, 1.0);
        assert_eq!(m, Movement::Idle);
        // The AI walks it along: no key of the player's is down, and its body walks and its frame runs
        let mut last = 0.0;
        for k in 1..20 {
            sim.players[slot].player.pos[2] += 4.5;
            let (m, frame, _) = watched_motion(&mut anim, &sim, slot, 0.03, 0.03 * k as f32, frames, 1.0, 1.0);
            // The speed seen is smoothed: it takes a few steps to be a walk
            if k > 6 {
                assert!(walks(m), "{m:?} at step {k}");
                assert_ne!(frame, last, "the frame stands still");
            }
            last = frame;
        }
        // It stops, and the body is idle again
        for k in 20..60 {
            watched_motion(&mut anim, &sim, slot, 0.03, 0.03 * k as f32, frames, 1.0, 1.0);
        }
        let (m, _, _) = watched_motion(&mut anim, &sim, slot, 0.03, 2.0, frames, 1.0, 1.0);
        assert_eq!(m, Movement::Idle);
    }
}
