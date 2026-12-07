use std::time::Instant;
use rogue_reborn::binds::Action;
use rogue_reborn::console::Console;
use rogue_reborn::sim::{self, squad::{Command, Squad}};
use crate::session::Session;
use crate::state::{Pressed, Timing, Toggles};
use crate::view::PlayerView;

// What the frame's clock and ticks read besides the loop's structs
pub struct TickPass {
    pub me: usize,
    pub base_speed: f32,
}

// What a frame's clock and ticks leave for the rest of the frame
pub struct FrameTicks {
    // The operative the player controls now: the one they had, or whoever took over from them
    pub me: usize,
    // The time since the last frame, as it was, and as the game takes it
    pub raw_dt: f32,
    pub step_dt: f32,
    // What happened in the ticks
    pub events: Vec<sim::Event>,
    // What the player did in the last tick, which the animation follows
    pub shown: sim::Input,
}

// The frame's time, the free view's movement, and the fixed ticks that feed the game. A key
// press counts for the first tick only, and the latches clear after the ticks only if one ran.
pub fn run_ticks(pass: TickPass, sim: &mut sim::Sim, session: &mut Session, squad: &mut Option<Squad>, toggles: &mut Toggles, timing: &mut Timing,
                 console: &Console<Toggles>, pview: &mut PlayerView, pressed: &mut Pressed) -> FrameTicks {
    let TickPass { base_speed, .. } = pass;
    let mut me = pass.me;
    let mut shown;
    // Time since the previous step, measured here so it covers render and vsync
    let raw_dt = timing.last_step.elapsed().as_secs_f32();
    let real_dt = raw_dt.min(0.05);
    timing.last_step = Instant::now();
    let fast = timing.fast.max(1);
    // The quick menu is open, alone: the game stands still, as the original pauses it under its
    // menu (the clock held, the sounds stopped). Nothing ticks or moves.
    if timing.paused {
        timing.tick_budget = 0.0;
        let mut shown = sim::Input::default();
        shown.set_look(pview.camera.yaw, pview.camera.pitch);
        return FrameTicks { me, raw_dt, step_dt: 0.0, events: Vec::new(), shown };
    }
    let step_dt = if timing.fixed_step { sim::TICK } else { real_dt } * fast as f32;
    // The smart-command button's gestures read the game's clock
    toggles.gestures.clock += step_dt as f64;
    // A server's game has its own say on the climb
    if session.net.is_none() {
        sim.climb = toggles.climb;
        sim.lean_move = toggles.lean_move;
        sim.smoke_cloud = toggles.smoke_cloud;
        if let Some(squad) = squad.as_mut() {
            squad.room_entry = toggles.team_room_entry;
        }
        // A recording plays back with the rule it was made under
        if session.playback.is_none() {
            sim.friendly_fire = toggles.friendly_fire;
        }
    }

    // In free-fly, the movement keys move the view. +speed makes it faster.
    if !toggles.first_person && session.playback.is_none() {
        let mut speed = base_speed;
        if console.down(Action::Speed) {
            speed *= 5.0;
        }
        let right = pview.camera.get_right();
        let yaw_rad = pview.camera.yaw.to_radians();
        let fwd_flat = [-yaw_rad.sin(), 0.0, -yaw_rad.cos()];
        // Desired horizontal displacement for this frame, in camera space
        let mut mv = [0.0f32; 2];
        if console.down(Action::Forward) {
            mv[0] += fwd_flat[0] * speed;
            mv[1] += fwd_flat[2] * speed;
        }
        if console.down(Action::Back) {
            mv[0] -= fwd_flat[0] * speed;
            mv[1] -= fwd_flat[2] * speed;
        }
        if console.down(Action::MoveLeft) {
            mv[0] -= (right[0] * speed) / 2.0;
            mv[1] -= (right[2] * speed) / 2.0;
        }
        if console.down(Action::MoveRight) {
            mv[0] += (right[0] * speed) / 2.0;
            mv[1] += (right[2] * speed) / 2.0;
        }
        // mv is per-frame at 60 FPS; scale so free-fly speed does not depend on frame rate
        pview.camera.position[0] += mv[0] * step_dt * 60.0;
        pview.camera.position[2] += mv[1] * step_dt * 60.0;
    }

    // Held before and after a round, the view stays where the game has it
    if session.net.is_some() && sim.frozen && toggles.first_person && sim.players[me].respawn_at.is_none() {
        let (yaw, pitch) = sim.players[me].look;
        (pview.camera.yaw, pview.camera.pitch) = sim::Input { yaw, pitch, ..sim::Input::default() }.look();
    }

    // A scene played back gives the orders it was given; one being recorded keeps them
    if let Some(replay) = session.scene_replay.as_mut() {
        if let Some(order) = replay.order_due() {
            pressed.squad = Some(order);
        }
    } else if let (Some(log), Some(order)) = (session.scene_log.as_mut(), pressed.squad) {
        log.order(order);
    }

    // The player takes over the next living member of the team: the view goes to them first, so
    // that what they do this frame is from where the new one stands
    if let Some(change @ (Command::Next | Command::TeamNext | Command::TeamPrev)) = pressed.squad {
        pressed.squad = None;
        let switched = squad.as_mut().and_then(|squad| match change {
            Command::TeamNext => squad.switch_team(sim, me, 1),
            Command::TeamPrev => squad.switch_team(sim, me, -1),
            _ => squad.switch(sim, me),
        });
        if let Some(to) = switched {
            sim.set_assist(me, 0.0);
            pview.follow(sim, to);
            me = to;
        }
    }

    // The kit's gadgets, alone only: the item key takes one out, the gun and grenade keys put it away
    let alone = session.net.is_none() && session.playback.is_none();
    let mut gadget_events: Vec<sim::Event> = Vec::new();
    if alone {
        if pressed.gun || pressed.grenade {
            sim.put_away_gadget(me);
        }
        if std::mem::take(&mut pressed.item) {
            sim.select_gadget(me);
        }
        if std::mem::take(&mut pressed.night) {
            sim.gadgets.loadout(me).toggle_night();
        }
        if std::mem::take(&mut pressed.zoom) {
            sim.cycle_zoom(me);
        }
        if std::mem::take(&mut pressed.detonate) {
            sim.detonate(me, &mut gadget_events);
        }
        if std::mem::take(&mut pressed.lock_door) {
            sim.lock_door_ahead(me);
        }
        toggles.zoom_factor = sim.magnification(me);
    }

    // The game runs in fixed ticks, however fast the frames come
    let moving = [Action::Forward, Action::Back, Action::MoveLeft, Action::MoveRight].into_iter().any(|a| console.down(a));
    let mut input = sim::Input {
        forward: console.down(Action::Forward),
        back: console.down(Action::Back),
        left: console.down(Action::MoveLeft),
        right: console.down(Action::MoveRight),
        run: running(console.down(Action::Speed), &mut toggles.run_latch, moving, console.down(Action::Walk)),
        crouch: pview.crouch_wanted,
        peek_left: console.down(Action::PeekLeft),
        peek_right: console.down(Action::PeekRight),
        fire: console.down(Action::Attack),
        use_key: pressed.use_key,
        reload: pressed.reload,
        gun: pressed.gun,
        grenade: pressed.grenade,
        firemode: pressed.firemode,
        toggle_culling: pressed.culling,
        observer: (!toggles.first_person).then(|| [pview.camera.position[0], pview.camera.position[1], -pview.camera.position[2]]),
        ..sim::Input::default()
    };
    input.set_look(pview.camera.yaw, pview.camera.pitch);
    shown = input;
    // An order to the teammates takes effect before the ticks it comes with
    let (aim, tap) = (pressed.squad_aim.take(), pressed.squad_tap.take());
    if let Some(order) = pressed.squad.take() {
        if let Some(squad) = squad.as_mut() {
            squad.command_aimed(sim, me, order, aim, tap);
        }
    }
    timing.tick_budget += step_dt;
    let mut events: Vec<sim::Event> = Vec::new();
    let mut ticks = 0;
    while timing.tick_budget >= sim::TICK && ticks < 5.max(fast) {
        // When the player's operative has fallen, the next living member of the team takes over
        if let Some(to) = squad.as_mut().and_then(|squad| squad.hand_over(sim, me)) {
            sim.set_assist(me, 0.0);
            pview.follow(sim, to);
            me = to;
            input.set_look(pview.camera.yaw, pview.camera.pitch);
            input.crouch = pview.crouch_wanted;
            input.observer = (!toggles.first_person).then(|| [pview.camera.position[0], pview.camera.position[1], -pview.camera.position[2]]);
        }
        // What the player does comes from the keys, or from the recording
        let mut tick_input = match (session.playback.as_mut(), session.scene_replay.as_mut()) {
            (Some(pb), _) => match pb.next_input() {
                Some(i) => i,
                None => break,
            },
            (None, Some(replay)) => match replay.next_tick() {
                Some(i) => {
                    // The view follows what was recorded
                    (pview.camera.yaw, pview.camera.pitch) = i.look();
                    pview.crouch_wanted = i.crouch;
                    i
                }
                None => break,
            },
            (None, None) => {
                if let Some(log) = session.scene_log.as_mut() {
                    log.tick(input);
                }
                input
            }
        };
        // A gadget in hand takes the fire button: it works the gadget, and the gun stays quiet
        let gadget_fire = alone && sim.gadgets.in_hand(me) && std::mem::take(&mut tick_input.fire);
        pview.prev_feet = sim.players[me].player.pos;
        // The aim assist, playing alone on a pad: narrower as the view narrows when aiming
        let assist = match (session.net.is_none() && session.playback.is_none() && toggles.pad_active, toggles.fov > 0.0) {
            (true, true) => sim::assist::capture(toggles.aim_assist, toggles.world_fov(pview.aim) / toggles.fov),
            _ => 0.0,
        };
        sim.set_assist(me, assist);
        events.extend(match session.net.as_mut() {
            // On a server the game is its to run: send it what the player did, and put
            // what it says into this copy
            Some((client, link)) => {
                let now = session.net_clock.elapsed().as_secs_f64();
                link.set_time(now);
                let news = client.tick(now, link, sim, tick_input);
                if let Some(rec) = session.net_recorder.as_mut() {
                    rec.ticked(now, tick_input, client, sim);
                }
                news
            }
            // Alone, the teammates play along with the player, each with the keys it would press
            None => match squad.as_mut() {
                Some(squad) => squad.tick(sim, me, tick_input),
                None => sim.tick(&[tick_input], sim::TICK),
            },
        });
        if alone {
            sim.gadget_tick(me, gadget_fire, sim::TICK, &mut events);
        }
        if let Some(rec) = session.recorder.as_mut() {
            rec.after_tick(&tick_input, sim);
        }
        if let Some(pb) = session.playback.as_mut() {
            if let Some(d) = pb.after_tick(sim) {
                eprintln!("DESYNC: {d}");
            }
            // The view follows the recorded player
            (pview.camera.yaw, pview.camera.pitch) = tick_input.look();
            toggles.first_person = tick_input.observer.is_none();
            if let Some(o) = tick_input.observer {
                pview.camera.position = [o[0], o[1], -o[2]];
            }
        }
        // Dropping in from the free view is a jump, not something to glide through
        if pview.was_free && tick_input.observer.is_none() {
            pview.prev_feet = sim.players[me].player.pos;
        }
        pview.was_free = tick_input.observer.is_some();
        shown = tick_input;
        // A key press counts once
        (input.use_key, input.reload, input.gun, input.grenade, input.firemode, input.toggle_culling) = (false, false, false, false, false, false);
        timing.tick_budget -= sim::TICK;
        ticks += 1;
    }
    if ticks > 0 {
        (pressed.use_key, pressed.reload, pressed.gun, pressed.grenade, pressed.firemode, pressed.culling) = (false, false, false, false, false, false);
    }
    // Past the limit the rest is dropped rather than caught up
    if timing.tick_budget >= sim::TICK {
        timing.tick_budget = 0.0;
    }

    events.extend(gadget_events);
    FrameTicks { me, raw_dt, step_dt, events, shown }
}

// Whether the player on foot runs: while +speed is held, or after a pad's click of it until the
// player stops moving or aims (+walk). Otherwise the player walks.
fn running(speed: bool, latch: &mut bool, moving: bool, aiming: bool) -> bool {
    if aiming || !moving {
        *latch = false;
    }
    !aiming && (speed || *latch)
}

#[cfg(test)]
mod tests {
    use super::running;

    #[test]
    fn walks_unless_speed_is_held() {
        let mut latch = false;
        assert!(!running(false, &mut latch, true, false));
        assert!(running(true, &mut latch, true, false));
        assert!(!running(true, &mut latch, true, true), "aiming walks");
    }

    #[test]
    fn a_pad_click_latches_until_stopping_or_aiming() {
        let mut latch = true;
        assert!(running(false, &mut latch, true, false));
        assert!(running(false, &mut latch, true, false));
        assert!(!running(false, &mut latch, false, false));
        assert!(!running(false, &mut latch, true, false), "stopping cleared it");
        let mut latch = true;
        assert!(!running(false, &mut latch, true, true));
        assert!(!latch);
    }
}
