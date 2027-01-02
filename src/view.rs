use rogue_reborn::concussion::Concussion;
use rogue_reborn::flash::Sight;
use rogue_reborn::{sim, sound};
use rogue_reborn::net::animation::{Animators, Doing};
use rogue_reborn::cam3p;
use rogue_reborn::follow_cam::Glide;
use rogue_reborn::net::watch::{THIRD_BACK, glide_pose, third_person, third_person_want};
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
    // The degrees up and down the camera may look while it is the player's own man (`Sim::look_limit`)
    pub look_limit: Option<f32>,
    // The Center View key is holding the view level (`center_view`)
    pub centered: bool,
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
    // The first gun on its way back after a grenade is thrown (`throw_to_gun`)
    pub after_throw: rogue_reborn::after_throw::AfterThrow,
    // A blast leaves the player shaken (the view), dazzled (a white veil) and deafened (muffled sound)
    pub shake: f32,
    pub veil: f32,
    // How far night vision has faded in (0 to 1, see `flash::Sight`)
    pub night_fade: f32,
    // What each man's eyes and ears are going through after a flashbang (see flash.rs), by slot, the
    // man the view is on, and the view's own lens, for placing another man's afterimage
    pub sights: std::collections::BTreeMap<usize, Sight>,
    pub viewed: usize,
    pub lens: (f32, f32),
    pub deaf: f32,
    // The added ring of this frame's blasts, its seconds and loudness, to be heard once (`due_ring`)
    ring_due: Option<(f32, f32)>,
    // ...and what they hear is dull: how much, and seconds since it began (see `sound::stunned_after`)
    pub stun: (f32, f32),
    // ...and flinches, and sees a grey tunnel for a moment
    pub concussion: Concussion,
    pub hit_marker_until: f32,
    // The crosshair's blink: one for each view, not cleared when the view goes to another man
    pub blink: std::cell::Cell<rogue_reborn::reticle::Blink>,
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
    // The head of the man the view is on, who is down, and whether his fall is over: set each frame, for the rooms drawn
    pub fallen_head: Option<([f32; 3], bool)>,
    /// While another man is watched: where his feet are, none for a camera that flies free
    watched: Option<Option<[f32; 3]>>,
    /// The room that view was drawn from, and the last log line's fall of it: whose, since when, whether over
    pub fallen_room: Option<u32>,
    pub fall_logged: Option<(usize, u32, bool)>,
    // How far the player has come to aiming, 0 to 1 (see fov.rs): +walk held brings it up
    pub aim: f32,
    // Under modern handling the transition that moves `aim` (it ends with the optic's move: `fov::AimMotion`)
    pub aim_motion: rogue_reborn::fov::AimMotion,
    // The view watches a man (the observer view): set each frame, read by the mouse and the camera
    pub watching: bool,
    pub watch_eye: Option<(Option<usize>, f32)>,
    // The third-person camera of the last frame drawn and its room, for the ears
    behind: Option<(Camera, Option<usize>)>,
}

// Further than the eye goes in a few ticks: it has jumped, as when a man crouched still sets off
const EYE_JUMP: f32 = 10.0;

impl PlayerView {
    /// Whether the view watches a man it does not control: the observer key's watching, or a fallen player's on a server
    pub fn watches(&self) -> bool {
        self.watching || self.watch.watching()
    }

    /// Where the sounds are heard from: the camera that draws the view
    pub fn ears(&self) -> &Camera {
        self.behind.as_ref().map_or(&self.camera, |(camera, _)| camera)
    }

    /// The room heard from at `at` (map space): none outside every room. Watching, the room of the man
    /// watched, or for a camera that flies free the room `at` is in; else the man's own, or the camera's
    /// behind him
    pub fn heard_room(&self, sim: &rogue_reborn::sim::Sim, me: usize, at: [f32; 3]) -> Option<usize> {
        let rooms = sim.level.rooms();
        let there = rooms.locate(at, None)?;
        let Some(watched) = self.watched else { return self.ears_room(sim.players[me].current_room) };
        let number = watched.and_then(|feet| sim.view_room(feet, at, &[]));
        number.and_then(|n| (0..rooms.rooms.len()).find(|&i| sim.visibility.number_of(i) == Some(n))).or(Some(there))
    }

    /// The room heard from: `own`, the man's, unless the camera is behind him in another
    pub fn ears_room(&self, own: Option<usize>) -> Option<usize> {
        self.behind.as_ref().and_then(|(_, room)| *room).or(own)
    }

    /// The camera the frame was drawn from and its room, where that is not the man's eyes
    pub fn set_ears(&mut self, behind: Option<(Camera, Option<usize>)>) {
        self.behind = behind;
    }

    /// The original's Center View, once a frame after whatever turns the view: while its key is held the view of the
    /// man the player plays (`own`) is level, at once, and stays so; left and right are not touched. It does nothing
    /// with MOUSE LOOK on (`mouse_look`) or with a stick that looks up and down (`stick_pitch`)
    pub fn center_view(&mut self, held: bool, mouse_look: bool, stick_pitch: bool, own: bool) {
        self.centered = held && own && !mouse_look && !stick_pitch;
        if self.centered {
            self.camera.pitch = 0.0;
        }
    }

    /// The degrees up and down a knock of the head may leave the view
    pub fn pitch_limit(&self) -> f32 {
        if self.centered {
            return 0.0;
        }
        self.look_limit.unwrap_or(rogue_reborn::sim::FREE_LOOK_LIMIT)
    }

    pub fn new(camera: Camera, eye_height: f32, feet: [f32; 3]) -> PlayerView {
        PlayerView {
            camera,
            look_limit: None,
            centered: false,
            eye_now: eye_height,
            eye_for: None,
            crouch_wanted: false,
            movement: Movement::Idle,
            player_frame: 0.0,
            player_hip_turn: 0.0,
            prev_feet: feet,
            was_free: false,
            after_throw: Default::default(),
            shake: 0.0,
            veil: 0.0,
            night_fade: 0.0,
            sights: Default::default(),
            viewed: 0,
            lens: (1.0, 1.0),
            deaf: 0.0,
            ring_due: None,
            stun: (0.0, f32::MAX),
            concussion: Concussion::default(),
            hit_marker_until: 0.0,
            blink: Default::default(),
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
            fallen_head: None,
            fallen_room: None,
            fall_logged: None,
            aim: 0.0,
            aim_motion: Default::default(),
            watching: false,
            watch_eye: None,
            behind: None,
            watched: None,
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

impl PlayerView {
    // The view of a man who is down, `held` the aim he was hit with: out of his eyes it stands a little over the head and
    // turns with it; behind him it is centred on the head and keeps the aim
    pub fn look_from_fallen(&mut self, head: &crate::render::characters::FallenHead, held: (f32, f32), behind: bool) {
        use rogue_reborn::death_view::{EYE_OVER_HEAD, fallen_look};
        let up = if behind { 0.0 } else { EYE_OVER_HEAD };
        self.camera.position = [head.at[0], head.at[1] + up, -head.at[2]];
        (self.camera.yaw, self.camera.pitch) = if behind { held } else { fallen_look(held, head.yaw, head.turn, head.standing) };
    }
}

// What the view reads besides the structs: the game, the player's slot and the frame's time
pub struct ViewPass<'a> {
    pub sim: &'a sim::Sim,
    pub me: usize,
    pub game_time: f32,
    pub step_dt: f32,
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

    // The eye goes to `target` as the frame's `dt` allows: with the original's heights at the speed they rise and sink at,
    // so that it moves each frame and not each tick, and at once over a jump; else it glides there
    fn move_eye(&mut self, target: f32, heights: bool, dt: f32) {
        let left = target - self.eye_now;
        if !heights {
            self.eye_now += left * (1.0 - (-dt * 15.0).exp());
        } else if left.abs() > EYE_JUMP {
            self.eye_now = target;
        } else {
            let step = rogue_reborn::collision::EYE_SPEED * dt;
            self.eye_now += left.clamp(-step, step);
        }
    }

    // Puts the camera at the player's eyes and returns where the player's feet are drawn
    pub fn eyes(&mut self, pass: &ViewPass, toggles: &Toggles, timing: &Timing) -> [f32; 3] {
        let ViewPass { sim, me, step_dt, .. } = *pass;
        // The view is at the player's eyes, between where they were a tick ago and now
        if toggles.first_person {
            let alpha = if timing.fixed_step { 1.0 } else { (timing.tick_budget / sim::TICK).clamp(0.0, 1.0) };
            let (a, b) = (self.prev_feet, sim.players[me].player.pos);
            let feet = [a[0] * (1.0 - alpha) + b[0] * alpha, a[1] * (1.0 - alpha) + b[1] * alpha, a[2] * (1.0 - alpha) + b[2] * alpha];
            let man = &sim.players[me];
            let params = sim.world.params();
            let eye_target = params.eye_of(man.player.crouched, man.eye_drop);
            self.settle_eye(me, eye_target);
            self.move_eye(eye_target, params.eye_heights, step_dt);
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
        // Dead on a server: the view goes down with the head of his body (`look_from_fallen`), or by the older rules sinks to
        // the floor and turns to whoever did it, and is given back the way it was when the player comes back
        match session.net.as_ref().and_then(|_| sim.players[me].respawn_at) {
            Some(_) if toggles.first_person && sim.rainbow_deaths => {
                (self.camera.yaw, self.camera.pitch) = *self.alive_look.get_or_insert((self.camera.yaw, self.camera.pitch));
            }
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
                if let Some(look) = self.alive_look.take() {
                    (self.camera.yaw, self.camera.pitch) = look_when_back(sim, me, look);
                }
                self.killed_by = None;
            }
        }

        // Dead in a round, the view is a teammate's (see net::watch)
        let watch_pose = match (&session.net, frame) {
            (Some((client, _)), Some(f)) => {
                let cx = WatchContext { sim: sim, frame: f, me, round: client.round, team_game, connected: client.status == Status::Connected, left_out: client.team.as_ref().is_some_and(|t| t.left_out) };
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
        self.watched = watch_pose.map(|_| self.watch.standing().map(|s| s.1));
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

    /// Puts the eyes and ears of the view on `me`, or on the man watched through his eyes
    pub fn view_on(&mut self, me: usize, watched: Option<usize>) {
        let now = watched.unwrap_or(me);
        if std::mem::replace(&mut self.viewed, now) != now {
            // Another man stands elsewhere: his room is looked up anew, not followed from where the last one stood
            self.view_area = None;
        }
    }

    /// Drops what stays on a man who is down. A man watched keeps his own.
    pub fn keep_sights(&mut self, alive: &dyn Fn(usize) -> bool) {
        self.sights.retain(|&slot, _| alive(slot));
    }

    /// Nothing of a blast or a flash goes on into a new round or a scene that starts over
    pub fn leave_scene(&mut self) {
        self.sights.clear();
        (self.shake, self.veil, self.deaf, self.stun, self.ring_due) = (0.0, 0.0, 0.0, (0.0, f32::MAX), None);
        self.concussion = Concussion::default();
    }

    /// A blast's added ring, its seconds and loudness, held until the frame's events are all in: of two, the louder
    pub fn ring_later(&mut self, ring: (f32, f32)) {
        if self.ring_due.is_none_or(|due| ring.1 > due.1) {
            self.ring_due = Some(ring);
        }
    }

    /// The one added ring to start now, if any. Where the original's ring has just started, the added one is left out.
    pub fn due_ring(&mut self) -> Option<(f32, f32)> {
        let due = self.ring_due.take();
        due.filter(|_| !self.sight().is_some_and(Sight::just_rung))
    }

    /// What the man the view is on sees and hears after a flashbang
    pub fn sight(&self) -> Option<&Sight> {
        self.sights.get(&self.viewed)
    }

    pub fn sight_mut(&mut self, slot: usize) -> &mut Sight {
        self.sights.entry(slot).or_default()
    }

    /// A flashbang goes off before the man at `slot`: `seconds` of daze if a level reached him (0 if
    /// none), `whiteout` if it was looked at with nothing in between (0 if not), where it was, and
    /// whether it went off in sight. A level whites his view and rings his ears for `ringing`
    /// seconds. One looked at leaves an afterimage, which shows when a white ends. An addition (the
    /// setting `flash_wash`): the short wash of one in sight but not looked at.
    pub fn flashed(&mut self, slot: usize, seconds: f32, whiteout: f32, point: [f32; 3], in_sight: bool, ringing: f32) {
        let sight = self.sight_mut(slot);
        if seconds > 0.0 {
            sight.hit(ringing);
        }
        if whiteout > 0.0 {
            sight.blast = Some(point);
        } else if in_sight {
            sight.washed();
        }
    }

    /// Puts each blast waiting to be placed on its man's screen there: for the man the view is on,
    /// as the view the world is drawn from looks now (the camera: eased eye height and peeking
    /// included); for another, from his own eyes and look (`eyes`)
    pub fn place_flash(&mut self, half_tan_y: f32, aspect: f32, eyes: &dyn Fn(usize) -> ([f32; 3], f32, f32)) {
        use rogue_reborn::flash::Afterimage;
        self.lens = (half_tan_y, aspect);
        let own = ([self.camera.position[0], self.camera.position[1], -self.camera.position[2]], self.camera.yaw, self.camera.pitch);
        let viewed = self.viewed;
        for (&slot, sight) in self.sights.iter_mut() {
            let Some(blast) = sight.blast.take() else { continue };
            let (eye, yaw, pitch) = if slot == viewed { own } else { eyes(slot) };
            let view = rogue_reborn::hud_layout::view_vector(eye, yaw, pitch, blast);
            // One that cannot be placed on the screen leaves the one already waiting alone
            if let Some(a) = Afterimage::project(view, half_tan_y, aspect) {
                sight.pending = Some(a);
            }
        }
    }

    /// Flashbangs' marks on the men's eyes and ears go on `step_dt` seconds
    pub fn fade_flash(&mut self, step_dt: f32) {
        self.sights.values_mut().for_each(|s| s.update(step_dt));
    }

    pub fn fade_blast(&mut self, audio: &mut Audio, step_dt: f32) {
        // A blast leaves the view shaken and whited out, and the sound muffled, for a while
        self.shake = (self.shake - 9.0 * step_dt).max(0.0);
        self.veil = (self.veil - 5.0 * step_dt).max(0.0);
        self.fade_flash(step_dt);
        let ringing = self.sight().map_or(0.0, Sight::ringing);
        self.deaf = (self.deaf - 0.2 * step_dt).max(0.0);
        self.concussion.update(step_dt);
        if let Some(snd) = audio.sound.as_mut() {
            snd.ringing_at(ringing);
            snd.master = audio.master_volume * (1.0 - 0.5 * self.deaf.min(1.0));
            self.stun.1 += step_dt;
            snd.set_muffle(sound::stunned_after(self.stun.0, self.stun.1));
        }
    }
}

/// Whether the view is the player's man's own, so that what holds his look holds the camera: not in free flight, not
/// with the map open, not while another man is watched
pub fn view_is_his_own(toggles: &Toggles, watching: bool) -> bool {
    toggles.first_person && !watching && !toggles.map.is_open()
}

/// Where the third-person view puts the camera: the original's (`watch::third_person`) from the
/// eyes and heading, 200 back and 100 up plus its rise, stopped 35 short of the level and kept out of it,
/// glided to (`follow_cam`); turned round the man by the orbit setting. `advance`, the man's slot and the
/// frame's time, is the frame's own call, which moves the glide; other calls in the frame read where it got.
pub fn third_person_pose(sim: &sim::Sim, camera: &Camera, toggles: &Toggles, view_dist: Option<f32>, advance: Option<(usize, f32)>) -> Pose {
    if toggles.fixed_view() {
        return FIXED.with_borrow(|(_, pose)| *pose);
    }
    let eye = [camera.position[0], camera.position[1], -camera.position[2]];
    if toggles.cam3p_active {
        let frame = CAM3P.with(|f| f.get());
        let orbit = if frame.watching { toggles.orbit } else { (0.0, 0.0) };
        return cam3p::place(sim, eye, camera.yaw, camera.pitch, orbit, &cam3p_params(toggles), &frame.state, frame.aim).0;
    }
    let (yaw, back) = (camera.yaw + toggles.orbit.0, view_dist.unwrap_or(THIRD_BACK));
    let place = |rise: f32| {
        let (pose, target) = third_person(sim, eye, yaw, camera.pitch, back, rise);
        (pose.eye, target)
    };
    let mut pose = GLIDE.with_borrow_mut(|glide| {
        let drawn = advance.map(|(slot, dt)| glide.frame(sim, slot, eye, toggles.camera_follow == "close", dt, &place));
        let (goal, _) = place(glide.rise);
        let at = drawn.or(glide.drawn()).unwrap_or(goal);
        glide_pose(at, goal, third_person_want(eye, yaw, camera.pitch, back, glide.rise).1, yaw)
    });
    pose.pitch = (pose.pitch + toggles.orbit.1).clamp(-89.0, 89.0);
    pose
}

/// One frame of a replay's fixed camera for the man `slot`: where it stands and how wide its view is, for the
/// frame's draws. Called once a frame, chosen or not.
pub fn fixed_step(sim: &sim::Sim, camera: &Camera, toggles: &mut Toggles, slot: usize) {
    FIXED.with_borrow_mut(|(fixed, pose)| {
        if !toggles.fixed_view() {
            fixed.leave();
            return;
        }
        let head = [camera.position[0], camera.position[1], -camera.position[2]];
        let ahead = sim::movement::forward(camera.yaw, camera.pitch);
        let look = [ahead[0], ahead[1], -ahead[2]];
        (*pose, toggles.fixed_width) = fixed.frame(sim, slot, head, look, sim.time);
    });
}

/// A frame drawn from the man's eyes: the third-person camera starts from his head next time
pub fn third_person_rest(sim: &sim::Sim, camera: &Camera, slot: usize, dt: f32) {
    let head = [camera.position[0], camera.position[1], -camera.position[2]];
    GLIDE.with_borrow_mut(|glide| glide.rest(sim, slot, head, dt));
}

thread_local! {
    /// A replay's fixed camera, and where it was last drawn from
    static FIXED: std::cell::RefCell<(rogue_reborn::fixed_cam::Fixed, Pose)> = std::cell::RefCell::new(Default::default());
    /// The third-person camera's glide (see `third_person_pose`)
    static GLIDE: std::cell::RefCell<Glide> = std::cell::RefCell::new(Glide::default());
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
    let seen = third_person_pose(sim, camera, toggles, view_dist, None);
    shift(seen.eye, seen.yaw, seen.pitch, point, view, fov)
}

/// The same for `point`, the one AUTO-TARGETING's aim is at: seen from the man's own eyes, or from the camera behind him
pub fn point_shift(sim: &sim::Sim, camera: &Camera, toggles: &Toggles, view_dist: Option<f32>, point: [f32; 3], view: [i32; 4], fov: f32) -> Option<[f32; 2]> {
    if toggles.behind() {
        let seen = third_person_pose(sim, camera, toggles, view_dist, None);
        shift(seen.eye, seen.yaw, seen.pitch, point, view, fov)
    } else {
        shift([camera.position[0], camera.position[1], -camera.position[2]], camera.yaw, camera.pitch, point, view, fov)
    }
}

/// How far `point` is from the middle of the 3D view `view` seen from `eye`, in pixels right and up; None behind it
fn shift(eye: [f32; 3], yaw: f32, pitch: f32, point: [f32; 3], view: [i32; 4], fov: f32) -> Option<[f32; 2]> {
    let (half_tan, aspect) = rogue_reborn::viewport::projection(view, fov);
    let ndc = rogue_reborn::hud_layout::project(eye, yaw, pitch, point, half_tan, aspect)?;
    let at = rogue_reborn::viewport::ndc_to_window(view, ndc);
    let middle = [view[0] as f32 + view[2] as f32 / 2.0, view[1] as f32 + view[3] as f32 / 2.0];
    Some([at[0] - middle[0], middle[1] - at[1]])
}

/// Whether the reticle is drawn where the aim's line ends, not at the middle of the view: in the
/// third-person view of the man watched or of the player's own, whose shots fly from the head
/// along the aim, not from the camera behind him (first person: the aim is the view's middle)
pub fn reticle_follows_aim(toggles: &Toggles, observing: bool) -> bool {
    // The over-the-shoulder camera's own man aims at the view's middle: the crosshair stays there
    toggles.behind() && (observing || toggles.first_person) && !(toggles.cam3p_active && !observing)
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
    let thrown = sim.throw_shown(slot, game_time);
    let doing = Doing {
        throwing: thrown.map(|s| s.share),
        reloading: p.reloading(game_time),
        firing: (p.gun_trigger && p.ammo > 0) || sim.zoom_shouldered(slot),
        crouched: p.player.crouched,
        wounds: p.wounds,
        leg_wounds: p.leg_wounds,
        load: sim.paced_load(rogue_reborn::eventlog::Actor::Player(slot)),
        fatigued: sim.tired(slot),
        slope: p.climb.took(),
    };
    let limp = p.leg_wounds > 0;
    anim.motion_clock = sim.motion_clock;
    let (movement, frame) = anim.update(slot, p.player.pos, yaw, dt, doing, |m| frames(m, doing.crouched, limp), speed_scale, anim_pace);
    let frame = thrown.and_then(|s| s.frame).filter(|_| movement == Movement::Throw).unwrap_or(frame);
    (movement, frame, anim.hip_turn(slot, yaw))
}

/// The look of a man who is back on his feet on a server: as it was (`before`), or in a game with seats the way his place faces
fn look_when_back(sim: &sim::Sim, me: usize, before: (f32, f32)) -> (f32, f32) {
    sim.seats.get(me).map_or(before, |s| (s.yaw, 0.0))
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

    #[test]
    fn center_view_levels_the_view_only_without_mouse_look_and_a_stick_that_looks() {
        let mut v = view();
        let at = |v: &mut PlayerView, held, mouse, stick, own| {
            v.camera.pitch = 30.0;
            v.camera.yaw = 45.0;
            v.center_view(held, mouse, stick, own);
            assert_eq!(v.camera.yaw, 45.0, "left and right are not touched");
            v.camera.pitch
        };
        assert_eq!(at(&mut v, true, false, false, true), 0.0, "level at once");
        assert_eq!(v.pitch_limit(), 0.0, "and nothing turns it up or down while it is held");
        assert_eq!(at(&mut v, false, false, false, true), 30.0, "only the release ends it");
        assert!(v.pitch_limit() > 0.0);
        assert_eq!(at(&mut v, true, true, false, true), 30.0, "nothing with MOUSE LOOK on");
        assert_eq!(at(&mut v, true, false, true, true), 30.0, "nothing with a stick that looks up and down");
        assert_eq!(at(&mut v, true, false, false, false), 30.0, "a watched man's view is not the player's to level");
    }

    // Taking over another man lets go of the aim in flight too: the new man starts from none, not from the old one's blend
    // A man who is down, played or watched: out of his eyes the view stands 10 over the head and tips with it; from behind it
    // is centred on the head and the aim is the one he was hit with
    #[test]
    fn a_point_aimed_at_beside_the_look_is_that_far_from_the_middle_of_the_view() {
        let view = [0, 0, 800, 600];
        let look = rogue_reborn::sim::movement::forward(0.0, 0.0);
        let ahead = [look[0] * 1000.0, 100.0 + look[1] * 1000.0, -look[2] * 1000.0];
        let eye = [0.0, 100.0, 0.0];
        let on = shift(eye, 0.0, 0.0, ahead, view, 90.0).unwrap();
        assert!(on[0].abs() < 0.1 && on[1].abs() < 0.1, "{on:?}");
        let up = shift(eye, 0.0, 0.0, [ahead[0], 200.0, ahead[2]], view, 90.0).unwrap();
        assert!(up[0].abs() < 0.1 && (up[1] - 40.0).abs() < 0.5, "a tenth of the way out, and up: {up:?}");
    }

    #[test]
    fn the_view_of_a_fallen_man_is_at_his_head_and_tips_only_out_of_his_eyes() {
        let turn = |deg: f32| { let (s, c) = (deg.to_radians() / 2.0).sin_cos(); [s, 0.0, 0.0, c] };
        for yaw in [0.0f32, 90.0, 180.0, 270.0] {
            let head = crate::render::characters::FallenHead { at: [10.0, 20.0, 30.0], turn: turn(-30.0), standing: turn(0.0), yaw: -yaw };
            let mut pview = PlayerView::new(Camera { position: [0.0; 3], yaw, pitch: 5.0 }, 165.0, [0.0; 3]);
            pview.look_from_fallen(&head, (yaw, 5.0), false);
            assert_eq!(pview.camera.position, [10.0, 30.0, -30.0]);
            let turned = (pview.camera.yaw - yaw + 540.0).rem_euclid(360.0) - 180.0;
            assert!(turned.abs() < 0.01 && (pview.camera.pitch - 35.0).abs() < 0.01, "facing {yaw}: {} {}", pview.camera.yaw, pview.camera.pitch);
            pview.look_from_fallen(&head, (yaw, 5.0), true);
            assert_eq!((pview.camera.position, pview.camera.yaw, pview.camera.pitch), ([10.0, 20.0, -30.0], yaw, 5.0));
        }
    }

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
    fn the_room_heard_is_the_watched_or_flown_cameras_and_none_outside_every_room() {
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        sim.add_player([0.0, 0.0, -350.0]);
        sim.players[0].current_room = Some(7);
        let mut v = view();
        let inside = [0.0, 100.0, 0.0];
        assert_eq!(v.heard_room(&sim, 0, inside), Some(7), "the man's own");
        for watched in [Some(None), Some(Some([0.0, 0.0, 0.0]))] {
            v.watched = watched;
            assert_eq!(v.heard_room(&sim, 0, inside), Some(0), "{watched:?}");
        }
        for watched in [None, Some(None), Some(Some([0.0, 0.0, 0.0]))] {
            v.watched = watched;
            assert_eq!(v.heard_room(&sim, 0, [9000.0, 100.0, 0.0]), None, "{watched:?}");
        }
    }

    #[test]
    fn the_aim_button_is_dead_for_whoever_watches() {
        let mut v = view();
        assert!(!v.watches());
        v.watching = true;
        assert!(v.watches(), "single-player observing");
        assert!(!crate::state::aim_wanted(true, true, v.watches(), false, false));
    }

    #[test]
    fn the_ears_are_at_the_camera_that_draws_the_view() {
        let mut v = view();
        v.camera.position = [1.0, 2.0, 3.0];
        assert_eq!(v.ears().position, [1.0, 2.0, 3.0]);
        assert_eq!(v.ears_room(Some(4)), Some(4), "in his eyes: his own room");
        v.set_ears(Some((Camera { position: [9.0, 8.0, 7.0], yaw: 90.0, pitch: 0.0 }, Some(6))));
        assert_eq!((v.ears().position, v.ears_room(Some(4))), ([9.0, 8.0, 7.0], Some(6)), "behind him");
        v.set_ears(None);
        assert_eq!(v.ears().position, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn with_a_scope_up_the_third_person_view_shows_his_eyes_and_back_out_goes_behind_again() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        toggles.third_person = true;
        assert!(toggles.behind() && reticle_follows_aim(&toggles, true));
        toggles.zoom_factor = 4.0;
        assert!(!toggles.behind() && !reticle_follows_aim(&toggles, true) && !reticle_follows_aim(&toggles, false));
        assert!(toggles.third_person, "the view key's mode stays");
        toggles.zoom_factor = 1.0;
        assert!(toggles.behind());
    }

    #[test]
    fn with_the_setting_off_the_camera_is_the_originals() {
        let sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut camera = Camera::new();
        camera.position = [0.0, 165.0, 0.0];
        camera.yaw = 0.0;
        let own = third_person_pose(&sim, &camera, &toggles, None, None);
        let (original, _) = third_person(&sim, [0.0, 165.0, 0.0], 0.0, 0.0, THIRD_BACK, 0.0);
        assert_eq!((own.eye, own.yaw, own.pitch), (original.eye, original.yaw, original.pitch));
        // On, and used: the camera sits off to a shoulder
        toggles.cam3p_modern = true;
        toggles.cam3p_active = cam3p::active(toggles.cam3p_modern, None);
        let modern = third_person_pose(&sim, &camera, &toggles, None, None);
        assert!(modern.eye != original.eye && modern.eye[0].abs() > 1.0, "{:?}", modern.eye);
        // The host does not allow it: the older camera again
        toggles.cam3p_active = cam3p::active(toggles.cam3p_modern, Some(false));
        assert_eq!(third_person_pose(&sim, &camera, &toggles, None, None).eye, original.eye);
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

    const AHEAD: [f32; 3] = [0.0, 170.0, -500.0];

    fn place(v: &mut PlayerView) {
        // Another man's eyes: the same spot, looking the same way
        v.place_flash(0.75, 4.0 / 3.0, &|_| ([0.0, 170.0, 0.0], 180.0, 0.0));
    }

    #[test]
    fn a_blast_ahead_is_placed_once_from_the_camera_and_waits_for_the_white_to_end() {
        let mut v = view();
        v.flashed(0, 3.0, 3.0, AHEAD, true, 20.0);
        place(&mut v);
        let s = v.sight().unwrap();
        assert!(s.blast.is_none() && s.white() && s.afterimage.is_none());
        let a = s.pending.expect("in front of the camera");
        assert!((a.at[0] - 0.5).abs() < 1e-3 && (a.at[1] - 0.5).abs() < 1e-3, "{a:?}");
        v.fade_flash(0.11);
        assert!(v.sight().unwrap().afterimage.is_some());
        // Behind the camera it leaves none
        let mut v = view();
        v.flashed(0, 3.0, 3.0, [0.0, 170.0, 500.0], true, 20.0);
        place(&mut v);
        assert!(v.sight().unwrap().pending.is_none());
    }

    #[test]
    fn a_watched_mans_view_is_as_dark_as_the_played_mans_in_the_same_state() {
        use rogue_reborn::flash::shade;
        let mut v = view();
        v.flashed(0, 3.0, 3.0, AHEAD, true, 20.0);
        v.flashed(1, 3.0, 3.0, AHEAD, true, 20.0);
        // The white, then half the way back
        v.fade_flash(0.11);
        v.fade_flash(2.5);
        let of = |v: &mut PlayerView, watched| {
            v.view_on(0, watched);
            shade(None, None, v.sight().is_some_and(|s| s.night()), v.sight().and_then(|s| s.light()))
        };
        let (played, watched) = (of(&mut v, None), of(&mut v, Some(1)));
        assert_eq!(played, watched);
        assert!((played.dark - 0.5).abs() < 0.01, "{played:?}");
    }

    // An operative takes one level less than the flash gave: a weak one gives him no white, and its
    // afterimage waits for a later flash that does
    #[test]
    fn a_flash_with_no_level_left_leaves_its_afterimage_waiting_for_the_next_white() {
        let mut v = view();
        v.flashed(0, 0.0, 3.0, AHEAD, true, 20.0);
        place(&mut v);
        v.fade_flash(5.0);
        let s = v.sight().unwrap();
        assert!(!s.white() && s.afterimage.is_none() && s.ringing() == 0.0 && s.light().is_none());
        assert_eq!(s.pending.unwrap().age, 0.0);
        v.flashed(0, 3.0, 0.0, AHEAD, true, 20.0);
        v.fade_flash(0.11);
        assert!(v.sight().unwrap().afterimage.is_some());
    }

    // Dead in a round, watching a teammate through his eyes: what a blast or a flash does to the man watched shows
    #[test]
    fn a_man_watched_through_his_eyes_keeps_his_flash() {
        let mut v = view();
        v.view_on(0, Some(1));
        v.flashed(1, 3.0, 3.0, AHEAD, true, 20.0);
        v.keep_sights(&|slot| slot == 1);
        assert!(v.sight().is_some_and(|s| s.white() && s.ringing() == 1.0));
        // Watched from outside, the view is on no one's eyes
        v.view_on(0, None);
        assert!(v.sight().is_none());
    }

    #[test]
    fn a_new_scene_keeps_nothing_of_a_blast() {
        let mut v = view();
        v.flashed(0, 3.0, 3.0, AHEAD, true, 20.0);
        (v.veil, v.deaf, v.shake, v.stun) = (1.0, 1.0, 1.0, (1.0, 0.0));
        v.ring_later((1.0, 0.2));
        v.leave_scene();
        assert!(v.sight().is_none());
        assert_eq!((v.veil, v.deaf, v.shake, v.stun.0, v.due_ring()), (0.0, 0.0, 0.0, 0.0, None));
    }

    // Each man has his own: the view shows the one it is on, a man watched as the player
    #[test]
    fn each_mans_flash_is_his_own_and_the_view_shows_the_man_it_is_on() {
        let mut v = view();
        v.flashed(1, 3.0, 3.0, AHEAD, true, 20.0);
        assert!(v.sight().is_none(), "the man the view is on saw nothing");
        place(&mut v);
        v.viewed = 1;
        let s = v.sight().unwrap();
        assert!(s.white() && s.pending.is_some() && s.ringing() == 1.0);
    }

    // The addition (the setting `flash_wash`): the pale wash of a flash not looked at shows only when it went
    // off in sight; one in another room, or behind a wall, leaves the view as it is
    #[test]
    fn the_wash_of_a_flash_not_looked_at_needs_it_in_sight() {
        let mut v = view();
        v.flashed(0, 3.0, 0.0, AHEAD, true, 20.0);
        assert!(v.sight().unwrap().wash() > 0.0);
        let mut v = view();
        v.flashed(0, 3.0, 0.0, AHEAD, false, 20.0);
        assert_eq!(v.sight().unwrap().wash(), 0.0);
    }

    #[test]
    fn with_the_originals_heights_the_eye_goes_at_one_speed_and_jumps_when_a_crouched_man_sets_off() {
        let mut v = view();
        v.eye_now = 150.0;
        v.move_eye(148.75, true, 1.0 / 240.0);
        assert!((v.eye_now - 149.6875).abs() < 1e-3, "{}", v.eye_now);
        v.eye_now = 75.0;
        v.move_eye(90.0, true, 1.0 / 240.0);
        assert_eq!(v.eye_now, 90.0);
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

    // The ladder's hold on the view is on the man's own view alone
    #[test]
    fn free_flight_the_map_and_another_mans_view_are_not_the_players_own() {
        let mut toggles = Toggles::new(&crate::args::Args::default(), 0);
        toggles.first_person = true;
        assert!(view_is_his_own(&toggles, false));
        assert!(!view_is_his_own(&toggles, true), "watching another");
        toggles.map.toggle();
        assert!(!view_is_his_own(&toggles, false), "the map");
        toggles.map.toggle();
        toggles.first_person = false;
        assert!(!view_is_his_own(&toggles, false), "free flight");
    }

    // The room the view starts in is followed step by step for one man; the next one stands somewhere else
    #[test]
    fn the_room_of_the_view_is_looked_up_anew_when_the_view_goes_to_another_man() {
        let mut v = view();
        let area = Some(((3, 1), [1.0, 2.0, 3.0]));
        v.view_on(4, None);
        v.view_area = area;
        v.view_on(4, None);
        assert_eq!(v.view_area, area, "the same man is followed on");
        v.view_on(8, None);
        assert_eq!(v.view_area, None, "taken over");
        v.view_area = area;
        v.view_on(8, Some(2));
        assert_eq!(v.view_area, None, "watched");
    }
}
