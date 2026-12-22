use std::time::Instant;
use rogue_reborn::binds::Action;
use rogue_reborn::console::Console;
use rogue_reborn::death_view;
use rogue_reborn::sim::{self, squad::{Command, RainbowAi, Squad, Switches}};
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
    // How many ticks of the sim ran this frame
    pub ticks: u32,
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
        return FrameTicks { me, raw_dt, step_dt: 0.0, events: Vec::new(), shown, ticks: 0 };
    }
    let step_dt = if timing.fixed_step { sim::TICK } else { real_dt } * fast as f32;
    // The smart-command button's gestures read the game's clock
    toggles.gestures.clock += step_dt as f64;
    // Alone, the settings say; a recording plays back with the rules it was made under, and one
    // being made keeps the settings it began with
    if session.net.is_none() {
        // The team's AI first, so that the rules below read what it is this frame
        // A test scene played again keeps the elite rules it was made under, and an older one plays
        // as it was made, before them
        let scene = scene_rules(toggles, session);
        if let Some(squad) = squad.as_mut() {
            set_team_for_frame(squad, toggles, scene, session.seed);
        }
        // A scene being recorded keeps the rules of its first frame, when the settings are all read
        if let Some(log) = session.scene_log.as_mut().filter(|l| l.header.elite.is_none()) {
            log.header.elite = Some(live_elite_rules(toggles));
        }
        // and whether its hunt's terrorists were made with their teams' drawn rules of engagement
        if let Some(log) = session.scene_log.as_mut().filter(|l| l.header.hunt_roe.is_none()) {
            log.header.hunt_roe = Some(session.spawned_hunt_roe);
        }
        let rules = rules_for_tick(toggles, squad.as_ref(), session);
        // and what its guns started in, the option and its rows, and the rules with a flag of their own it really had (a card that turns the
        // hunt's rules of engagement off has none of them)
        let hunt_roe = session.spawned_hunt_roe;
        if let Some(log) = session.scene_log.as_mut().filter(|l| l.header.start_modes.is_none()) {
            let c = toggles.start_modes().codes();
            log.header.start_modes = Some([c[0], c[1], c[2], c[3], toggles.start_global() as u8]);
            log.header.rule_flags = rogue_reborn::recording::RuleFlags::of(&scene_effective(rules, hunt_roe));
        }
        rules.apply(sim);
        if let Some(squad) = squad.as_mut() {
            squad.room_entry = rules.room_entry;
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

    // An order that came in the same frame as another waits a frame for its turn
    pressed.promote_queued_order();

    // A scene played back gives the orders it was given; one being recorded keeps them
    if let Some(replay) = session.scene_replay.as_mut() {
        if let Some(order) = replay.order_due() {
            pressed.squad = Some(order);
        }
    } else if let (Some(log), Some(order)) = (session.scene_log.as_mut(), pressed.squad) {
        log.order(order);
    }

    // The player takes over the next living member of the team: the view goes to them first, so
    // that what they do this frame is from where the new one stands. The squad-next key is ours
    // (the original has no such key): it takes over at once, even while a fallen operative's body
    // is still going down, when the original's takeover waits for the fall to end.
    if let Some(change @ (Command::Next | Command::TeamNext | Command::TeamPrev | Command::Observe)) = pressed.squad {
        pressed.squad = None;
        // The observer key (the original's): the player's team goes on under the AI and the view
        // watches, from behind, or the player takes the leader of the team watched. While
        // watching, the team keys change the team watched and no one's control.
        let watching = squad.as_ref().is_some_and(|s| s.observing());
        let switched = squad.as_mut().and_then(|squad| match change {
            Command::Observe => squad.observe(sim, me),
            Command::TeamNext if watching => squad.watch_team(sim, me, 1),
            Command::TeamPrev if watching => squad.watch_team(sim, me, -1),
            _ if watching => None,
            Command::TeamNext => squad.switch_team(sim, me, 1),
            Command::TeamPrev => squad.switch_team(sim, me, -1),
            _ => squad.switch(sim, me),
        });
        if change == Command::Observe && switched.is_some() {
            let now = squad.as_ref().is_some_and(|s| s.observing());
            pview.observer_toggled = Some(now);
            // Watching begins in the view from behind (the original's); leaving it keeps the view
            if now {
                toggles.third_person = true;
            }
        }
        if let Some(to) = switched {
            sim.set_assist(me, 0.0);
            // A raised scope does not stay up on the body left behind when taking over (observing leaves AI zoom alone)
            if !watching {
                sim.reset_zoom(me);
            }
            pview.follow(sim, to);
            me = to;
        }
    }

    // Watching, the look keys do nothing: the view takes the heading of the operative watched
    follow_watched_look(squad.as_ref(), sim, me, pview);

    // The over-the-shoulder camera, when the player has it on and the host (if any) allows it: one
    // camera for the man the player plays, one taken over and one watched
    pview.watching = squad.as_ref().is_some_and(|s| s.observing());
    toggles.cam3p_active = rogue_reborn::cam3p::active(toggles.cam3p_modern, session.joined.as_ref().map(|s| s.cam3p)) && toggles.first_person && toggles.third_person;
    if toggles.cam3p_active {
        crate::view::cam3p_step(sim, &pview.camera, toggles, me, pview.aim, pview.watching, step_dt);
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
        // Without gun handling the scope presses are worked here as they were; with it each waits for the tick that takes it (below)
        if !sim.gun_handling {
            let observing = squad.as_ref().is_some_and(|s| s.observing());
            apply_zoom_actions(sim, me, pressed, observing);
        }
        if std::mem::take(&mut pressed.detonate) {
            sim.detonate(me, &mut gadget_events);
        }
        if std::mem::take(&mut pressed.lock_door) {
            sim.lock_door_ahead(me);
        }
        if std::mem::take(&mut pressed.puck) {
            sim.put_puck(me);
        }
        if std::mem::take(&mut pressed.quiet_room) {
            sim.quiet_room_here(me);
        }
        toggles.zoom_factor = sim.magnification(me);
    }

    // With gun handling a scope edge is part of a tick's input, worked by the sim itself (so a recording and a scene have it too): it
    // waits here, in the order it came, for a tick to take it. While watching, or playing a recording or a scene (which bring their own),
    // an edge made now is no one's. Without gun handling the edges are the flags `apply_zoom_actions` took.
    forget_zoom_edges(pressed, sim.gun_handling, session.playback.is_some() || session.scene_replay.is_some(), squad.as_ref().is_some_and(|s| s.observing()));
    // The game runs in fixed ticks, however fast the frames come
    let moving = [Action::Forward, Action::Back, Action::MoveLeft, Action::MoveRight].into_iter().any(|a| console.down(a));
    let mut input = sim::Input {
        forward: console.down(Action::Forward),
        back: console.down(Action::Back),
        left: console.down(Action::MoveLeft),
        right: console.down(Action::MoveRight),
        run: running(console.down(Action::Speed), &mut toggles.run_latch, moving, console.down(Action::Walk), toggles.always_run),
        // Alone only (a server never has the rule), and only with the setting on
        stick: if alone && toggles.pad_analog_walk { toggles.pad_push } else { 0 },
        crouch: pview.crouch_wanted,
        peek_left: console.down(Action::PeekLeft),
        peek_right: console.down(Action::PeekRight),
        fire: console.down(Action::Attack),
        use_key: pressed.use_key || !pressed.use_held.is_empty(),
        reload: pressed.reload,
        gun: pressed.gun,
        grenade: pressed.grenade,
        firemode: pressed.firemode,
        toggle_culling: pressed.culling,
        observer: (!toggles.first_person).then(|| [pview.camera.position[0], pview.camera.position[1], -pview.camera.position[2]]),
        ..sim::Input::default()
    };
    input.set_look(pview.camera.yaw, pview.camera.pitch);
    // The over-the-shoulder camera: the man aims at the point the view's middle rests on
    let modern_aim = toggles.cam3p_active && !pview.watching && session.playback.is_none() && session.scene_replay.is_none();
    if modern_aim {
        let aim = crate::view::cam3p_man_aim(sim, &pview.camera, toggles);
        input.set_look(aim.yaw, aim.pitch);
    }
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
    // When the player's operative has fallen, the next living member of the team takes over once
    // the body is down, at a key (see death_view.rs); a recording keeps it as the team key that
    // does the same
    let key = std::mem::take(&mut pressed.takeover);
    if let (true, Some(fallen), Some(squad)) = (key, fallen_at(sim, me), squad.as_mut()) {
        let own_team = squad.team_slots(me);
        let to = death_view::takes_over(sim.time, fallen, key).then(|| squad.hand_over(sim, me)).flatten();
        if let Some(to) = to {
            if let Some(log) = session.scene_log.as_mut() {
                log.order(if own_team.contains(&to) { Command::Next } else { Command::TeamNext });
            }
            sim.set_assist(me, 0.0);
            // A raised scope does not stay up on the body left behind
            sim.reset_zoom(me);
            pview.follow(sim, to);
            me = to;
            input.set_look(pview.camera.yaw, pview.camera.pitch);
            if modern_aim {
                let aim = crate::view::cam3p_man_aim(sim, &pview.camera, toggles);
                input.set_look(aim.yaw, aim.pitch);
            }
            input.crouch = pview.crouch_wanted;
            input.observer = (!toggles.first_person).then(|| [pview.camera.position[0], pview.camera.position[1], -pview.camera.position[2]]);
        }
    }
    let mut ticks = 0;
    while timing.tick_budget >= sim::TICK && ticks < 5.max(fast) {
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
                // The aim assist is part of what the man did, kept with it: for the man the player plays, on a pad, alone (a man
                // watched has none)
                if sim.gun_handling {
                    // The next scope edge, a tick each. On a server the host works no scope for a client: a joined game's optic is the
                    // client's own, worked here once and stepped below, and nothing of it is sent
                    let edge = pressed.take_zoom_edge();
                    if session.net.is_some() {
                        sim.apply_zoom_bits(me, edge);
                        input.zoom = 0;
                    } else {
                        input.zoom = edge;
                    }
                    input.assist = sim::assist::for_frame(sim::assist::Source {
                        live_alone: session.net.is_none(),
                        pad_active: toggles.pad_fires(),
                        observing: squad.as_ref().is_some_and(|s| s.observing()),
                        level: toggles.aim_assist,
                        fov: toggles.world_fov(pview.aim),
                        fov_set: toggles.fov,
                    });
                }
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
        if !sim.gun_handling {
            let assist = match (session.net.is_none() && session.playback.is_none() && toggles.pad_active, toggles.fov > 0.0) {
                (true, true) => sim::assist::capture(toggles.aim_assist, toggles.world_fov(pview.aim) / toggles.fov),
                _ => 0.0,
            };
            sim.set_assist(me, assist);
        }
        events.extend(match session.net.as_mut() {
            // On a server the game is its to run: send it what the player did, and put
            // what it says into this copy
            Some((client, link)) => {
                let now = session.net_clock.elapsed().as_secs_f64();
                link.set_time(now);
                let news = rogue_reborn::hitch::exclusive(rogue_reborn::hitch::Phase::Net, || client.tick(now, link, sim, tick_input));
                // The client's optic is its own timeline: the host's tick does not move it, so it moves here
                sim.step_optics(sim::TICK);
                if let Some(rec) = session.net_recorder.as_mut() {
                    rec.ticked(now, tick_input, client, sim);
                }
                news
            }
            // Alone, the teammates play along with the player, each with the keys it would press
            None => match squad.as_mut() {
                Some(squad) => rogue_reborn::hitch::exclusive(rogue_reborn::hitch::Phase::Squad, || squad.tick(sim, me, tick_input)),
                None => sim.tick(&[tick_input], sim::TICK),
            },
        });
        if alone {
            sim.gadget_tick(me, gadget_fire, sim::TICK, &mut events);
            // The grunt of a hit man a player controls: a sound only, after the tick has heard its noises
            events.extend(sim.hit_grunts());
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
        // A key press counts once (except use while a use key stays held)
        if pressed.use_held.is_empty() {
            input.use_key = false;
        }
        (input.reload, input.gun, input.grenade, input.firemode, input.toggle_culling) = (false, false, false, false, false);
        input.zoom = 0;
        timing.tick_budget -= sim::TICK;
        ticks += 1;
    }
    if alone || sim.gun_handling {
        toggles.zoom_factor = sim.magnification(me);
    }
    if ticks > 0 {
        (pressed.use_key, pressed.reload, pressed.gun, pressed.grenade, pressed.firemode, pressed.culling) = (false, false, false, false, false, false);
    }
    // The ticks turned the one watched: the view turns with him, not with the mouse
    follow_watched_look(squad.as_ref(), sim, me, pview);
    // Past the limit the rest is dropped rather than caught up
    if timing.tick_budget >= sim::TICK {
        timing.tick_budget = 0.0;
    }

    events.extend(gadget_events);
    FrameTicks { me, raw_dt, step_dt, events, shown, ticks: ticks as u32 }
}

// Watching (the original's observer mode), the player's look input turns neither the view nor an
// aim: the view's heading is the one of the operative watched, whom the AI turns. Where the camera
// stands to watch him is not known yet, so the third-person view behind him is what shows.
fn follow_watched_look(squad: Option<&Squad>, sim: &sim::Sim, me: usize, pview: &mut PlayerView) {
    if squad.is_some_and(|s| s.observing()) {
        let (yaw, pitch) = sim.players[me].look;
        (pview.camera.yaw, pview.camera.pitch) = sim::Input { yaw, pitch, ..sim::Input::default() }.look();
    }
}

// The elite rules the settings give now, for a test scene's log to keep (the parts `push` and
// `clearwait`, and whether the guns handle as modern, whatever makes them so)
pub fn live_elite_rules(toggles: &Toggles) -> rogue_reborn::testrun_replay::EliteRules {
    let parts = Switches::parse(toggles.elite_off).unwrap_or(Switches::ALL);
    rogue_reborn::testrun_replay::EliteRules { push: parts.push, modern_handling: toggles.modern_handling(), clearwait: parts.clearwait, fire: Some(parts.fire), elite: Some(RainbowAi::of(toggles.rainbow_ai).unwrap_or_default() == RainbowAi::Elite), friendly_fire: Some(toggles.friendly_fire), friends: Some(parts.friends) }
}

// The rules the settings give a game played alone. The elite team (and with it the sim's free
// doors) is what the squad runs as, so there is one answer to whether it is on.
fn live_rules(toggles: &Toggles, squad: Option<&Squad>, rules_off: &[String]) -> rogue_reborn::recording::Rules {
    rogue_reborn::recording::Rules::live(&toggles.live_settings(), squad.is_some_and(Squad::frees_doors), rules_off)
}

// Gives the squad the settings that shape its teammates: who drives them, which elite parts are
// left out, whether the player's senses count, and the tactical maps (which elite needs). Alone
// only, as the squad is: no recording or server carries it. Called every frame, and it changes
// nothing that is already so.
fn team_ai(toggles: &Toggles) -> (RainbowAi, Switches) {
    let ai = RainbowAi::of(toggles.rainbow_ai).unwrap_or_default();
    // The console refuses a bad list, so a bad one here can only be one a script wrote straight in
    let switches = Switches { player_senses: toggles.elite_player_senses, ..Switches::parse(toggles.elite_off).unwrap_or(Switches::ALL) };
    (ai, switches)
}

/// The rules a scene is made under, as its flags and version say them: its hunt's rules of engagement as the card left them, and the
/// rules that follow them in the order the versions keep them off with them
fn scene_effective(mut rules: rogue_reborn::recording::Rules, hunt_roe: bool) -> rogue_reborn::recording::Rules {
    rules.hunt_roe &= hunt_roe && rules.closed_head_aim;
    rules.hostage_enemy &= rules.hunt_roe;
    rules.hunt_holds &= rules.hostage_enemy;
    rules.advance_retarget &= rules.hunt_holds;
    rules.radio_lines &= rules.advance_retarget;
    rules.grenade_location &= rules.radio_lines;
    rules.walk_sweep &= rules.grenade_location;
    rules.area_floors &= rules.walk_sweep;
    rules.human_collision &= rules.area_floors;
    rules.fire_select &= rules.area_floors;
    rules.gun_handling &= rules.area_floors;
    rules.terrorist_pace &= rules.area_floors;
    rules.tap_growth &= rules.area_floors;
    rules.bullet_sight &= rules.area_floors;
    rules.sound_layers &= rules.area_floors;
    rules
}

/// What a test scene played again goes by in place of the settings: the elite rules it was made
/// under (or, for an older scene, those of before them), and the recording version of its rules
#[derive(Clone, Copy)]
struct SceneRules {
    elite: rogue_reborn::testrun_replay::EliteRules,
    version: u8,
    /// The rules it was played by that have a bit of their own (`recording::RuleFlags`)
    flags: rogue_reborn::recording::RuleFlags,
    /// Whether its hunt's terrorists ran their teams' drawn rules of engagement (`testrun_replay::Header::hunt_rule`)
    hunt_roe: bool,
    /// What its guns started in (`testrun_replay::Header::start_modes`), when it was recorded with it
    starts: Option<(rogue_reborn::sim::arms::StartModes, rogue_reborn::sim::arms::StartPref)>,
}

impl SceneRules {
    /// The team's parts with the scene's `push` and `clearwait`
    fn switches(self, own: Switches) -> Switches {
        Switches { push: self.elite.push, clearwait: self.elite.clearwait, fire: self.elite.fire.unwrap_or(own.fire), friends: self.elite.friends.unwrap_or(own.friends), ..own }
    }
}

fn scene_rules(toggles: &Toggles, session: &Session) -> Option<SceneRules> {
    let r = session.scene_replay.as_ref()?;
    Some(SceneRules { elite: rogue_reborn::testrun_replay::EliteRules::for_replay(r.header.elite, toggles.handling == "modern"), version: r.header.rules, flags: r.header.rule_flags, hunt_roe: r.header.hunt_rule(), starts: header_starts(&r.header) })
}

/// What a scene's guns started in, as its header keeps it
fn header_starts(h: &rogue_reborn::testrun_replay::Header) -> Option<(rogue_reborn::sim::arms::StartModes, rogue_reborn::sim::arms::StartPref)> {
    let c = h.start_modes?;
    Some((rogue_reborn::sim::arms::StartModes::from_codes([c[0], c[1], c[2], c[3]])?, rogue_reborn::sim::arms::StartPref::from_code(c[4])?))
}

/// The start modes a scene being recorded keeps for all its length: the ones its first frame wrote to its header (a guns' start
/// is read again by every gun drawn later, a terrorist's sidearm among them, so a changed setting must not reach it)
fn recorded_starts(session: &Session) -> Option<(rogue_reborn::sim::arms::StartModes, rogue_reborn::sim::arms::StartPref)> {
    kept_starts(session.scene_replay.is_some(), session.scene_log.as_ref().map(|l| &l.header))
}

/// `recorded_starts` for a game that plays a scene again (the scene's own are used then) or records one with `header`
fn kept_starts(replaying: bool, header: Option<&rogue_reborn::testrun_replay::Header>) -> Option<(rogue_reborn::sim::arms::StartModes, rogue_reborn::sim::arms::StartPref)> {
    if replaying {
        return None;
    }
    header_starts(header?)
}

/// The rules a tick of `session`'s game goes by: its recording's, the recording being made's, or the live ones, a scene
/// played again held to its own (`frame_rules`)
pub(crate) fn rules_for_tick(toggles: &Toggles, squad: Option<&Squad>, session: &mut Session) -> rogue_reborn::recording::Rules {
    let scene = scene_rules(toggles, session);
    let mut live = scene_live(live_rules(toggles, squad, &session.rules_off), scene);
    if let Some((rows, global)) = recorded_starts(session) {
        (live.start_modes, live.start_global) = (rows, global);
    }
    frame_rules(session.playback.as_ref(), session.recorder.as_mut(), live, scene)
}

/// The live rules with the scene's handling in place of the setting's
fn scene_live(mut live: rogue_reborn::recording::Rules, scene: Option<SceneRules>) -> rogue_reborn::recording::Rules {
    if let Some(s) = scene {
        live.modern_handling = s.elite.modern_handling;
        // The friendly fire a scene was made under, when it kept it, whatever the setting is now
        live.friendly_fire = s.elite.friendly_fire.unwrap_or(live.friendly_fire);
        // and the start modes it was played with, whatever the settings say now
        if let Some((rows, global)) = s.starts {
            live.start_modes = rows;
            live.start_global = global;
        }
    }
    live
}

/// The rules this frame goes by: a recording's, a recording being made's, or the `live` ones, with a scene played
/// again held to the rules of its own version. A recording made while a scene plays again keeps the scene's rules,
/// so that it replays as it was played.
fn frame_rules(playback: Option<&rogue_reborn::recording::Playback>, recorder: Option<&mut rogue_reborn::recording::Recorder>, live: rogue_reborn::recording::Rules, scene: Option<SceneRules>) -> rogue_reborn::recording::Rules {
    let rules = rogue_reborn::recording::Rules::for_frame(playback, recorder, scene_escort(live, scene));
    scene_escort(rules, scene)
}

/// A scene played back goes by the rules it was recorded under: one recorded before the escort
/// rule still has the old hostages
fn scene_escort(mut rules: rogue_reborn::recording::Rules, scene: Option<SceneRules>) -> rogue_reborn::recording::Rules {
    if let Some(s) = scene {
        rules.escort_sight &= rogue_reborn::recording::escort_sight_in(s.version);
        rules.team_zones &= rogue_reborn::recording::team_zones_in(s.version);
        rules.no_surrender &= rogue_reborn::recording::no_surrender_in(s.version);
        rules.body_rooms &= rogue_reborn::recording::body_rooms_in(s.version);
        rules.closed_head_aim &= rogue_reborn::recording::closed_head_aim_in(s.version);
        // As the scene's terrorists were made (`Session::spawned_hunt_roe`), whatever the card says now
        rules.hunt_roe = s.hunt_roe && rules.closed_head_aim;
        // The hostage rule as the scene's version and its hunt rule have it (a file keeps it only with the hunt's), whatever
        // the card says now
        rules.hostage_enemy = rogue_reborn::recording::hostage_enemy_in(s.version) && rules.hunt_roe;
        // And the hunt step's rule with the hostage rule
        rules.hunt_holds = rogue_reborn::recording::hunt_holds_in(s.version) && rules.hostage_enemy;
        // And the remembered-threat rule with the hunt step's
        rules.advance_retarget = rogue_reborn::recording::advance_retarget_in(s.version) && rules.hunt_holds;
        // And the radio's lines with the remembered-threat rule
        rules.radio_lines = rogue_reborn::recording::radio_lines_in(s.version) && rules.advance_retarget;
        // And the GrenadeLocation rule with the radio's lines
        rules.grenade_location = rogue_reborn::recording::grenade_location_in(s.version) && rules.radio_lines;
        // And the walk sweep's rule with the GrenadeLocation rule
        rules.walk_sweep = rogue_reborn::recording::walk_sweep_in(s.version) && rules.grenade_location;
        // And the area floors' rule with the walk sweep's
        rules.area_floors = rogue_reborn::recording::area_floors_in(s.version) && rules.walk_sweep;
        // And men passing each other as the original's with the area floors' rule
        rules.human_collision = s.flags.has(rogue_reborn::recording::RuleFlags::HUMAN_COLLISION) && rules.area_floors;
        // And the fire mode's rule, as its flag has it, with the area floors' rule
        rules.fire_select = s.flags.has(rogue_reborn::recording::RuleFlags::FIRE_SELECTION) && rules.area_floors;
        // And gun handling with the scene's flag: an older scene has none, its assist and scope presses are the live ones
        rules.gun_handling = s.flags.has(rogue_reborn::recording::RuleFlags::GUN_HANDLING) && rules.area_floors;
        // And the terrorists' pace by its own bit, likewise
        rules.terrorist_pace = s.flags.has(rogue_reborn::recording::RuleFlags::TERRORIST_PACE) && rules.area_floors;
        // And a single round's opening by its own bit
        rules.tap_growth = s.flags.has(rogue_reborn::recording::RuleFlags::TAP_GROWTH) && rules.area_floors;
        rules.bullet_sight = s.flags.has(rogue_reborn::recording::RuleFlags::BULLET_SIGHT) && rules.area_floors;
        rules.sound_layers = s.flags.has(rogue_reborn::recording::RuleFlags::SOUND_LAYERS) && rules.area_floors;
    }
    rules
}

/// The rules a game alone goes by now and the team's AI with its parts on or off, as the log of
/// a run's settings has them (see `settinglog`): what `Rules::for_frame` gives, read without
/// changing anything (a scene played again by its own rules, as the tick takes them), and the
/// handling the sim holds. The saved settings are logged apart, as saved.
pub fn rules_in_force(toggles: &Toggles, squad: Option<&Squad>, session: &Session, sim: &sim::Sim) -> crate::settinglog::Pairs {
    let scene = scene_rules(toggles, session);
    let live = scene_live(live_rules(toggles, squad, &session.rules_off), scene);
    let rules = scene_escort(rogue_reborn::recording::Rules::in_force(session.playback.as_ref(), session.recorder.as_ref(), live), scene);
    let (ai, switches) = team_ai(toggles);
    let switches = scene.map_or(switches, |s| s.switches(switches));
    crate::settinglog::rules(&rules, &format!("{ai:?}"), &format!("{switches:?}"), sim.modern_handling, &session.rules_off)
}

// The settings that shape the team (`Squad::take_settings`), as the settings give them now
fn team_settings(toggles: &Toggles) -> rogue_reborn::sim::squad::TeamSettings {
    let (ai, switches) = team_ai(toggles);
    rogue_reborn::sim::squad::TeamSettings {
        ai,
        switches,
        tactical_maps: toggles.wants_tactical_maps(),
        wait_arcs: toggles.team_wait_arcs,
        snipe_anywhere: toggles.snipe_anywhere,
        search_hint: toggles.team_search_hint,
        search_known: toggles.team_search_known,
    }
}

/// The team's settings for a frame: the settings', and under a scene played again its own team AI and parts, given in one
/// update, so that the elite state is not built and dropped between the two
fn set_team_for_frame(squad: &mut Squad, toggles: &Toggles, scene: Option<SceneRules>, seed: u64) {
    let mut settings = team_settings(toggles);
    if let Some(scene) = scene {
        // A scene plays under the team AI it was made with, whatever the setting is now, and its own parts
        if let Some(elite) = scene.elite.elite {
            settings.ai = if elite { RainbowAi::Elite } else { RainbowAi::Original };
        }
        settings.switches = scene.switches(settings.switches);
    }
    squad.take_settings(&settings, seed);
}

fn set_team_ai(squad: &mut Squad, toggles: &Toggles, seed: u64) {
    squad.take_settings(&team_settings(toggles), seed);
}

// Whether the player on foot runs: while +speed is held, or after a pad's click of it until the
// player stops moving or aims (+walk). Otherwise the player walks. With the original's ALWAYS RUN
// the key is the other way round, for the player only: the player runs unless it is held (the
// original's run key releases the run it starts in); aiming walks as before.
fn running(speed: bool, latch: &mut bool, moving: bool, aiming: bool, always_run: bool) -> bool {
    if aiming || !moving {
        *latch = false;
    }
    let held = speed || *latch;
    !aiming && (held != always_run)
}

/// What a frame forgets of the scope edges before its ticks: with gun handling those of a man watched and of a game that plays a
/// recording or a scene (which bring their own); without it only the log, which it does not use: the flags stay for the older path, and the
/// release a press's frame put off waits for the next frame
fn forget_zoom_edges(pressed: &mut Pressed, gun_handling: bool, replaying: bool, observing: bool) {
    if !gun_handling {
        pressed.zoom_log.clear();
    } else if replaying || observing {
        pressed.clear_zoom();
    }
}

/// Takes the zoom button/wheel presses of a game without gun handling, draining them even while observing, and works them on `me`
/// at once, as they always were (with gun handling they wait for a tick: `Pressed::take_zoom_edge`)
fn apply_zoom_actions(sim: &mut sim::Sim, me: usize, pressed: &mut Pressed, observing: bool) {
    let bits = pressed.zoom_bits(false);
    if !observing {
        sim.apply_zoom_bits(me, bits);
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_zoom_actions, forget_zoom_edges, frame_rules, live_rules, running, scene_effective, scene_escort, scene_live, kept_starts, set_team_ai, set_team_for_frame, team_ai, SceneRules};
    use crate::args::Args;
    use crate::state::{Pressed, Toggles};
    use rogue_reborn::sim::squad::{RainbowAi, Squad};

    fn demo_squad_sim() -> (rogue_reborn::sim::Sim, usize) {
        let mut sim = rogue_reborn::net::setup::build_sim(&rogue_reborn::net::lab::demo_setup()).unwrap();
        let slot = sim.add_player([0.0, 0.0, -350.0]).unwrap();
        (sim, slot)
    }

    #[test]
    fn calling_set_ai_every_frame_does_not_rebuild_the_elite_state() {
        let (mut sim, me) = demo_squad_sim();
        let mut toggles = Toggles::new(&Args::default(), 0);
        toggles.rainbow_ai = "elite";
        let mut squad = Squad::new(None);
        set_team_ai(&mut squad, &toggles, 9);
        assert_eq!(squad.elite_view().map(|e| e.built_at()), Some(0));
        for _ in 0..30 {
            set_team_ai(&mut squad, &toggles, 9);
            squad.tick(&mut sim, me, rogue_reborn::sim::Input::default());
        }
        assert_eq!(squad.elite_view().map(|e| e.built_at()), Some(0), "built again");
        // Back to the original: dropped. Elite again: new.
        toggles.rainbow_ai = "original";
        set_team_ai(&mut squad, &toggles, 9);
        assert!(squad.elite_view().is_none());
        toggles.rainbow_ai = "elite";
        set_team_ai(&mut squad, &toggles, 9);
        assert_eq!(squad.elite_view().map(|e| e.built_at()), Some(30));
    }

    #[test]
    fn a_scene_with_another_team_ai_than_the_setting_keeps_its_elite_state_from_frame_to_frame() {
        use rogue_reborn::testrun_replay::EliteRules;
        let (mut sim, me) = demo_squad_sim();
        let mut toggles = Toggles::new(&Args::default(), 0);
        toggles.rainbow_ai = "original";
        let elite = EliteRules { push: true, modern_handling: false, clearwait: true, fire: Some(true), elite: Some(true), friendly_fire: None, friends: None };
        let scene = Some(SceneRules { elite, version: rogue_reborn::recording::VERSION, hunt_roe: true, flags: Default::default(), starts: None });
        let mut squad = Squad::new(None);
        set_team_for_frame(&mut squad, &toggles, scene, 9);
        assert_eq!(squad.elite_view().map(|e| e.built_at()), Some(0));
        for _ in 0..30 {
            set_team_for_frame(&mut squad, &toggles, scene, 9);
            squad.tick(&mut sim, me, rogue_reborn::sim::Input::default());
        }
        assert_eq!(squad.elite_view().map(|e| e.built_at()), Some(0), "built again under the saved AI");
    }

    #[test]
    fn a_scene_being_recorded_keeps_the_start_modes_its_first_frame_wrote() {
        use rogue_reborn::sim::arms::{StartModes, StartPref};
        use rogue_reborn::testrun_replay::Header;
        let none = Header::default();
        assert_eq!(kept_starts(false, Some(&none)), None, "before the first frame wrote them, the settings say");
        assert_eq!(kept_starts(false, None), None);
        let kept = StartModes([StartPref::Safety, StartPref::Single, StartPref::Inherit, StartPref::Burst]);
        let h = Header { start_modes: Some([kept.codes()[0], kept.codes()[1], kept.codes()[2], kept.codes()[3], StartPref::Auto as u8]), ..Header::default() };
        assert_eq!(kept_starts(false, Some(&h)), Some((kept, StartPref::Auto)));
        assert_eq!(kept_starts(true, Some(&h)), None, "a scene played again has its own, through the scene's rules");
    }

    #[test]
    fn the_squad_takes_the_parts_to_leave_out_and_the_players_senses_from_the_settings() {
        let mut toggles = Toggles::new(&Args::default(), 0);
        toggles.rainbow_ai = "elite";
        let mut squad = Squad::new(None);
        set_team_ai(&mut squad, &toggles, 1);
        assert!(squad.switches.cover && squad.switches.sight && !squad.switches.player_senses);
        toggles.elite_off = "cover,sight";
        toggles.elite_player_senses = true;
        set_team_ai(&mut squad, &toggles, 1);
        assert!(!squad.switches.cover && !squad.switches.sight && squad.switches.watch && squad.switches.player_senses);
        // A list that is not one (the console refuses it) leaves every part on
        toggles.elite_off = "flying";
        set_team_ai(&mut squad, &toggles, 1);
        assert!(squad.switches.cover && squad.switches.sight);
    }

    /// The start a game makes (main): the settings, the config file read over them, then the first
    /// frame's rules
    fn first_frame_handling(config: &str, name: &str) -> (bool, bool) {
        let dir = std::env::temp_dir().join(format!("rr-first-frame-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.cfg");
        std::fs::write(&file, config).unwrap();
        let (mut sim, _) = demo_squad_sim();
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut console = crate::state::console(&mut toggles);
        rogue_reborn::config::ConfigFile::new(Ok(file.clone())).load(&mut console, &mut toggles, &mut Vec::new());
        let live = live_rules(&toggles, None, &[]);
        rogue_reborn::recording::Rules::for_frame(None, None, live).apply(&mut sim);
        let shown = crate::settinglog::settings(&console, &mut toggles).iter().any(|(n, v)| n == "handling" && v == "modern");
        let _ = std::fs::remove_dir_all(&dir);
        (sim.modern_handling, shown)
    }

    #[test]
    fn a_game_started_with_modern_handling_saved_plays_it_from_its_first_frame() {
        // The owner's report: modern saved, classic played. A start that reads the saved file
        // gives the sim modern handling on its first frame, and the settings log says so
        assert_eq!(first_frame_handling("handling modern\nfov 102\n", "modern"), (true, true));
        assert_eq!(first_frame_handling("fov 102\n", "none"), (false, false));
        assert_eq!(first_frame_handling("handling original\n", "original"), (false, false));
    }

    #[test]
    fn the_rules_log_names_the_handling_in_force_and_the_elite_parts() {
        let (sim, _) = demo_squad_sim();
        let mut toggles = Toggles::new(&Args::default(), 0);
        toggles.handling = "modern";
        toggles.elite_off = "cover";
        let live = live_rules(&toggles, None, &[]);
        let (ai, switches) = team_ai(&toggles);
        let p = crate::settinglog::rules(&rogue_reborn::recording::Rules::in_force(None, None, live), &format!("{ai:?}"), &format!("{switches:?}"), sim.modern_handling, &[]);
        let get = |n: &str| p.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
        assert_eq!(get("modern_handling").as_deref(), Some("true"));
        assert_eq!(get("elite_cover").as_deref(), Some("false"));
        assert_eq!(get("elite_sight").as_deref(), Some("true"));
    }

    #[test]
    fn the_rules_log_of_a_scene_played_again_has_the_scenes_rules_not_the_settings() {
        use rogue_reborn::testrun_replay::EliteRules;
        // The settings say original handling and every elite part on; the scene was made with
        // modern handling, no push, and before the escort rule
        let toggles = Toggles::new(&Args::default(), 0);
        let scene = Some(SceneRules { elite: EliteRules { push: false, modern_handling: true, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None }, version: rogue_reborn::recording::ESCORT_SIGHT_FROM - 1, hunt_roe: false, flags: Default::default(), starts: None });
        let rules = scene_escort(scene_live(live_rules(&toggles, None, &[]), scene), scene);
        assert!(!toggles.modern_handling() && rules.modern_handling);
        assert!(live_rules(&toggles, None, &[]).escort_sight && !rules.escort_sight);
        let (_, own) = team_ai(&toggles);
        let applied = scene.unwrap().switches(own);
        assert!(own.push && !applied.push && !applied.clearwait);
        // No scene: the settings' own
        assert_eq!(scene_live(live_rules(&toggles, None, &[]), None).modern_handling, toggles.modern_handling());
    }

    /// A game recorded while a scene of version 94 plays again keeps that scene's rules: its file has no closed head
    /// aim, whatever the settings say, so that it replays as it was played
    #[test]
    fn a_recording_made_while_an_older_scene_plays_keeps_the_scenes_rules() {
        use rogue_reborn::recording::{CLOSED_HEAD_AIM_FROM, Header, Recorder, Rules};
        use rogue_reborn::testrun_replay::EliteRules;
        let toggles = Toggles::new(&Args::default(), 0);
        let scene = Some(SceneRules { elite: EliteRules { push: false, modern_handling: false, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None }, version: CLOSED_HEAD_AIM_FROM - 1, hunt_roe: false, flags: Default::default(), starts: None });
        let live = scene_live(live_rules(&toggles, None, &[]), scene);
        assert!(live.closed_head_aim && live.hunt_roe && live.hostage_enemy && live.hunt_holds && live.advance_retarget && live.radio_lines && live.grenade_location && live.walk_sweep && live.area_floors && live.human_collision);
        let header = Header {
            build: String::new(), map: "demo".to_string(), npcs: u32::MAX, cap_counts_player: false, own_spawn: None, camera: [0.0; 3],
            yaw: 0.0, pitch: 0.0, seed: 1, magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, culling: true,
            doors_open: None, model: String::new(), no_models: true, model_yaw: None, actor: None, mission: None, god: false,
            difficulty: rogue_reborn::mission::Difficulty::Medium, rules: Rules::default(), terrorists: None, hunt: Default::default(),
        };
        let mut recorder = Recorder::new(header);
        assert!(!frame_rules(None, Some(&mut recorder), live, scene).closed_head_aim);
        let (sim, _) = demo_squad_sim();
        recorder.after_tick(&rogue_reborn::sim::Input::default(), &sim);
        // What the recording keeps, read back with no scene: the scene's rules, off
        let kept = frame_rules(None, Some(&mut recorder), live, None);
        assert!(!kept.closed_head_aim && !kept.hunt_roe && !kept.hostage_enemy && !kept.hunt_holds && !kept.advance_retarget && !kept.radio_lines && !kept.grenade_location && !kept.walk_sweep && !kept.area_floors && !kept.human_collision);
    }

    /// A scene of this version played with its card's hunt rule off keeps it off when played again, though the card
    /// (or the live rules) now has it on; one played with it on keeps it on, though the card now turns it off
    #[test]
    fn a_scene_played_again_has_its_own_hunt_rule_not_the_cards() {
        use rogue_reborn::testrun_replay::EliteRules;
        let toggles = Toggles::new(&Args::default(), 0);
        let elite = EliteRules { push: false, modern_handling: false, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None };
        for (kept, card_off) in [(false, false), (true, true)] {
            let flags = rogue_reborn::recording::RuleFlags::live(&if kept { Vec::new() } else { vec!["hunt_roe".to_string()] });
            let scene = Some(SceneRules { elite, version: rogue_reborn::recording::VERSION, hunt_roe: kept, flags, starts: None });
            let off = if card_off { vec!["hunt_roe".to_string()] } else { Vec::new() };
            let live = scene_live(live_rules(&toggles, None, &off), scene);
            assert_eq!(live.hunt_roe, !card_off);
            let rules = frame_rules(None, None, live, scene);
            assert_eq!(rules.hunt_roe, kept, "kept {kept}");
            // The hostage rule goes with the hunt's, so that the file keeps them both
            assert_eq!(rules.hostage_enemy, kept, "kept {kept}");
            // And the hunt step's rule with the hostage rule
            assert_eq!(rules.hunt_holds, kept, "kept {kept}");
            // And the remembered-threat rule with the hunt step's
            assert_eq!(rules.advance_retarget, kept, "kept {kept}");
            // And the radio's lines with the remembered-threat rule
            assert_eq!(rules.radio_lines, kept, "kept {kept}");
            // And the GrenadeLocation rule with the radio's lines
            assert_eq!(rules.grenade_location, kept, "kept {kept}");
            // And the walk sweep's rule with the GrenadeLocation rule
            assert_eq!(rules.walk_sweep, kept, "kept {kept}");
            // And the area floors' rule with the walk sweep's
            assert_eq!(rules.area_floors, kept, "kept {kept}");
            assert_eq!(rules.human_collision, kept, "kept {kept}");
            assert!(rules.storable());
        }
    }

    /// A scene keeps men passing each other (`Rules::human_collision`) as a bit of its rule flags: one of the current version with the bit
    /// clear plays without it, though the live rules have it on
    #[test]
    fn a_scene_played_again_has_men_passing_as_the_original_by_its_own_rule_flag() {
        use rogue_reborn::recording::{RuleFlags, VERSION};
        use rogue_reborn::testrun_replay::EliteRules;
        let toggles = Toggles::new(&Args::default(), 0);
        let elite = EliteRules { push: false, modern_handling: false, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None };
        for set in [false, true] {
            let flags = RuleFlags::from_bits(if set { RuleFlags::HUMAN_COLLISION } else { 0 }).unwrap();
            let scene = Some(SceneRules { elite, version: VERSION, hunt_roe: true, flags, starts: None });
            let live = scene_live(live_rules(&toggles, None, &[]), scene);
            assert!(live.human_collision);
            let rules = frame_rules(None, None, live, scene);
            assert_eq!((rules.human_collision, rules.area_floors, rules.storable()), (set, true, true), "bit set {set}");
        }
    }

    /// A scene keeps gun handling as bit 3 of its rule flags: one without it is played again with the live pad's assist and presses, as it
    /// was made, though the live rules have the rule on
    #[test]
    fn a_scene_played_again_has_gun_handling_by_its_own_rule_flag() {
        use rogue_reborn::recording::{RuleFlags, VERSION};
        use rogue_reborn::testrun_replay::EliteRules;
        let toggles = Toggles::new(&Args::default(), 0);
        let elite = EliteRules { push: false, modern_handling: false, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None };
        for set in [false, true] {
            let flags = RuleFlags::from_bits(RuleFlags::HUMAN_COLLISION | if set { RuleFlags::GUN_HANDLING } else { 0 }).unwrap();
            let scene = Some(SceneRules { elite, version: VERSION, hunt_roe: true, flags, starts: None });
            let live = scene_live(live_rules(&toggles, None, &[]), scene);
            assert!(live.gun_handling);
            assert_eq!(frame_rules(None, None, live, scene).gun_handling, set, "bit set {set}");
        }
    }

    /// A scene of the gun handling rule keeps the friendly fire setting and the elite `friends` part it was made under: played again under
    /// other settings it plays by its own
    #[test]
    fn a_scene_played_again_pins_friendly_fire_and_the_friends_part_review() {
        use rogue_reborn::testrun_replay::EliteRules;
        let mut toggles = Toggles::new(&Args::default(), 0);
        toggles.friendly_fire = true;
        let elite = EliteRules { push: false, modern_handling: false, clearwait: false, fire: None, elite: None, friendly_fire: Some(false), friends: Some(false) };
        let scene = Some(SceneRules { elite, version: rogue_reborn::recording::VERSION, hunt_roe: true, flags: Default::default(), starts: None });
        let live = scene_live(live_rules(&toggles, None, &[]), scene);
        assert!(!live.friendly_fire, "the scene's own, not the setting now");
        assert!(!scene.unwrap().switches(rogue_reborn::sim::squad::Switches::ALL).friends);
        // Made with them on, it stays on whatever the setting is now
        toggles.friendly_fire = false;
        let on = EliteRules { friendly_fire: Some(true), friends: Some(true), ..elite };
        let scene = Some(SceneRules { elite: on, ..scene.unwrap() });
        assert!(scene_live(live_rules(&toggles, None, &[]), scene).friendly_fire);
        // One without them goes by the settings
        let old = Some(SceneRules { elite: EliteRules { friendly_fire: None, friends: None, ..elite }, ..scene.unwrap() });
        assert!(!scene_live(live_rules(&toggles, None, &[]), old).friendly_fire);
        // And the log of a game being made keeps what the settings are
        let kept = super::live_elite_rules(&toggles);
        assert_eq!((kept.friendly_fire, kept.friends), (Some(false), Some(true)));
    }

    /// A scene keeps the terrorists' pace (`Rules::terrorist_pace`) as bit 2 of its rule flags
    #[test]
    fn a_scene_played_again_has_the_terrorists_pace_by_its_own_rule_flag() {
        use rogue_reborn::recording::{RuleFlags, VERSION};
        use rogue_reborn::testrun_replay::EliteRules;
        let toggles = Toggles::new(&Args::default(), 0);
        let elite = EliteRules { push: false, modern_handling: false, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None };
        for set in [false, true] {
            let flags = RuleFlags::from_bits(if set { RuleFlags::TERRORIST_PACE } else { 0 }).unwrap();
            let scene = Some(SceneRules { elite, version: VERSION, hunt_roe: true, flags, starts: None });
            let live = scene_live(live_rules(&toggles, None, &[]), scene);
            assert!(live.terrorist_pace);
            assert_eq!(frame_rules(None, None, live, scene).terrorist_pace, set, "bit set {set}");
        }
    }


    #[test]
    fn a_scene_states_the_rule_flags_it_really_had() {
        use rogue_reborn::recording::RuleFlags;
        let live = rogue_reborn::recording::Rules::live(&Default::default(), true, &[]);
        assert!(live.fire_select && live.human_collision);
        assert_eq!(RuleFlags::of(&scene_effective(live, true)).bits(), RuleFlags::HUMAN_COLLISION | RuleFlags::FIRE_SELECTION | RuleFlags::TERRORIST_PACE | RuleFlags::GUN_HANDLING | RuleFlags::TAP_GROWTH | RuleFlags::BULLET_SIGHT | RuleFlags::SOUND_LAYERS);
        // A card that turns the hunt's rules of engagement off has neither
        let off = scene_effective(live, false);
        assert!(!off.hunt_roe && !off.fire_select && !off.human_collision && !off.terrorist_pace && !off.gun_handling);
        assert_eq!(RuleFlags::of(&off).bits(), 0);
    }

    /// A scene of version 98 played again has no radio lines, its hunt step's rule kept
    #[test]
    fn a_scene_of_version_98_played_again_has_no_radio_lines() {
        use rogue_reborn::testrun_replay::EliteRules;
        let toggles = Toggles::new(&Args::default(), 0);
        let elite = EliteRules { push: false, modern_handling: false, clearwait: false, fire: None, elite: None, friendly_fire: None, friends: None };
        let scene = Some(SceneRules { elite, version: rogue_reborn::recording::HUNT_HOLDS_FROM, hunt_roe: true, flags: Default::default(), starts: None });
        let live = scene_live(live_rules(&toggles, None, &[]), scene);
        assert!(live.radio_lines);
        let rules = frame_rules(None, None, live, scene);
        assert!(rules.hunt_holds && !rules.radio_lines && rules.storable());
    }

    // `rrlab campaign` plays by the rules a game played alone with the settings as they start has:
    // the same rules, field by field, from the same function, in the sim and the squad. Needs the
    // game's data.
    #[test]
    fn the_campaign_lab_plays_by_the_rules_of_a_live_game_alone() {
        use rogue_reborn::score::{self, Ai, Mission};
        if !std::path::Path::new("data/mission").is_dir() {
            eprintln!("SKIPPED: no game data in data/mission");
            return;
        }
        let file = rogue_reborn::mission::find(std::path::Path::new("tm01"), rogue_reborn::mission::Difficulty::Medium).expect("tm01's file");
        let m = Mission { label: "tm01".into(), file };
        for (ai, setting) in [(Ai::Original, "original"), (Ai::Elite, "elite")] {
            let game = score::live_mission_game(&m, 1, ai, score::elite_switches("", false).unwrap(), rogue_reborn::mission::Difficulty::Medium).unwrap();
            let mut toggles = Toggles::new(&Args::default(), 0);
            toggles.rainbow_ai = setting;
            let live = live_rules(&toggles, Some(&game.squad), &[]);
            assert_eq!(game.rules, Some(live), "{setting}");
            let s = &game.sim;
            assert_eq!((s.armour_damage, s.plan_execution, s.original_terrorists, s.operative_sight, s.modern_handling, s.free_doors, s.fear_and_stealth, s.friendly_fire),
                (live.armour_damage, live.plan_execution, live.original_terrorists, live.operative_sight, live.modern_handling, live.rainbow_ai_elite, live.fear_and_stealth, live.friendly_fire), "{setting}");
            assert!(s.armour_damage && s.plan_execution && s.operative_sight, "{setting}: the live rules are on");
            assert_eq!(game.squad.room_entry, live.room_entry, "{setting}");
            // And the team's settings, as `set_team_ai` gives them every frame
            assert_eq!(game.squad.team_settings(), super::team_settings(&toggles), "{setting}");
        }
    }

    // What the lab plays with is what a game starts with: the rules' settings and the team's, for
    // either AI, the same as fresh settings give. Needs no game data.
    #[test]
    fn the_labs_settings_are_the_settings_a_game_starts_with() {
        use rogue_reborn::score::{self, Ai};
        let off = score::elite_switches("", false).unwrap();
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert_eq!(rogue_reborn::recording::LiveSettings::default(), toggles.live_settings());
        assert_eq!(score::live_settings(Ai::Original, off), toggles.live_settings());
        assert_eq!(score::team_settings(Ai::Original, off), super::team_settings(&toggles));
        toggles.rainbow_ai = "elite";
        assert_eq!(score::live_settings(Ai::Elite, off), toggles.live_settings());
        assert_eq!(score::team_settings(Ai::Elite, off), super::team_settings(&toggles));
    }

    #[test]
    fn a_card_that_turns_fear_and_stealth_off_gets_a_game_without_it() {
        let (mut sim, _) = demo_squad_sim();
        let toggles = Toggles::new(&Args::default(), 0);
        live_rules(&toggles, None, &[]).apply(&mut sim);
        assert!(sim.fear_and_stealth);
        live_rules(&toggles, None, &["fear_and_stealth".to_string()]).apply(&mut sim);
        assert!(!sim.fear_and_stealth);
    }

    #[test]
    fn live_rules_turn_plan_execution_on_and_a_card_can_turn_it_off() {
        let (mut sim, _) = demo_squad_sim();
        let toggles = Toggles::new(&Args::default(), 0);
        assert!(!sim.plan_execution, "a server's game (build_sim) has it off");
        let rules = live_rules(&toggles, None, &[]);
        assert!(rules.plan_execution);
        rules.apply(&mut sim);
        assert!(sim.plan_execution);
        // The card's rules_off, by the name the start of the game asks too
        let off = ["plan_execution".to_string()];
        assert!(!live_rules(&toggles, None, &off).plan_execution);
        assert_eq!(live_rules(&toggles, None, &off).plan_execution, rogue_reborn::recording::live_plan_execution(&off));
        live_rules(&toggles, None, &off).apply(&mut sim);
        assert!(!sim.plan_execution);
        // The other rules a card names leave it on
        assert!(live_rules(&toggles, None, &["ladder_walls".to_string()]).plan_execution);
    }

    #[test]
    fn live_rules_turn_aim_at_seen_part_on_and_a_card_can_turn_it_off() {
        let (mut sim, _) = demo_squad_sim();
        let toggles = Toggles::new(&Args::default(), 0);
        assert!(!sim.aim_at_seen_part, "a server's game (build_sim) has it off");
        let rules = live_rules(&toggles, None, &[]);
        assert!(rules.aim_at_seen_part);
        rules.apply(&mut sim);
        assert!(sim.aim_at_seen_part);
        let off = ["aim_at_seen_part".to_string()];
        assert!(!live_rules(&toggles, None, &off).aim_at_seen_part);
        live_rules(&toggles, None, &off).apply(&mut sim);
        assert!(!sim.aim_at_seen_part);
        // The other rules a card names leave it on, and it leaves them on
        assert!(live_rules(&toggles, None, &["plan_execution".to_string()]).aim_at_seen_part);
        assert!(live_rules(&toggles, None, &off).plan_execution);
    }

    #[test]
    fn live_rules_give_terrorists_the_difficulty_skills_unless_a_card_turns_it_off() {
        let toggles = Toggles::new(&Args::default(), 0);
        assert!(live_rules(&toggles, None, &[]).difficulty_skills);
        let off = ["difficulty_skills".to_string()];
        assert!(!live_rules(&toggles, None, &off).difficulty_skills);
        assert!(live_rules(&toggles, None, &off).plan_execution, "the other rule stays on");
        assert!(live_rules(&toggles, None, &["plan_execution".to_string()]).difficulty_skills);
    }

    #[test]
    fn live_rules_turn_armour_damage_on_and_a_card_can_turn_it_off() {
        let (mut sim, _) = demo_squad_sim();
        let toggles = Toggles::new(&Args::default(), 0);
        assert!(!sim.armour_damage, "a server's game (build_sim) has it off");
        let rules = live_rules(&toggles, None, &[]);
        assert!(rules.armour_damage);
        rules.apply(&mut sim);
        assert!(sim.armour_damage);
        let off = ["armour_damage".to_string()];
        assert!(!live_rules(&toggles, None, &off).armour_damage);
        live_rules(&toggles, None, &off).apply(&mut sim);
        assert!(!sim.armour_damage);
        // The other rules a card names leave it on
        assert!(live_rules(&toggles, None, &["plan_execution".to_string()]).armour_damage);
    }

    #[test]
    fn live_rules_turn_hearing_the_reaction_and_the_terrorists_other_rules_on_and_a_card_can_turn_each_off() {
        let (mut sim, _) = demo_squad_sim();
        let mut toggles = Toggles::new(&Args::default(), 0);
        let four = |s: &rogue_reborn::sim::Sim| [s.original_hearing, s.heard_reaction, s.original_terrorists, s.fear_reactions];
        let six = |s: &rogue_reborn::sim::Sim| [s.hear_through_walls, s.walk_to_any_sound, s.room_centre_patrol, s.bored_body_notice, s.panic_to_cover, s.generated_cover];
        assert_eq!(four(&sim), [false; 4], "a server's game (build_sim) has none");
        assert_eq!(six(&sim), [false; 6]);
        // Hearing, the reaction to it, the terrorists' other rules and their fear reactions are on
        // unless a card turns them off
        for off in [Vec::new(), vec!["original_hearing".to_string()], vec!["plan_execution".to_string()], vec!["original_terrorists".to_string()], vec!["heard_reaction".to_string(), "fear_reactions".to_string()]] {
            let hearing = !off.contains(&"original_hearing".to_string());
            let other = !off.contains(&"original_terrorists".to_string());
            let reaction = !off.contains(&"heard_reaction".to_string());
            let fear = !off.contains(&"fear_reactions".to_string());
            let rules = live_rules(&toggles, None, &off);
            assert_eq!([rules.original_hearing, rules.heard_reaction, rules.original_terrorists, rules.fear_reactions], [hearing, reaction, other, fear], "{off:?}");
            rules.apply(&mut sim);
            assert_eq!(four(&sim), [hearing, reaction, other, fear], "{off:?}");
            assert_eq!(six(&sim), [false; 6], "{off:?}");
        }
        // Hearing through walls and the panic run to cover follow their settings, off by default
        assert!(!toggles.hear_through_walls && !toggles.panic_to_cover);
        toggles.hear_through_walls = true;
        live_rules(&toggles, None, &[]).apply(&mut sim);
        assert_eq!(six(&sim), [true, false, false, false, false, false]);
        // So does the walk to see any sound
        toggles.walk_to_any_sound = true;
        live_rules(&toggles, None, &[]).apply(&mut sim);
        assert_eq!(six(&sim), [true, true, false, false, false, false]);
        (toggles.hear_through_walls, toggles.walk_to_any_sound, toggles.panic_to_cover) = (false, false, true);
        live_rules(&toggles, None, &[]).apply(&mut sim);
        assert_eq!(six(&sim), [false, false, false, false, true, false]);
        // And the patrol to the rooms' centres
        assert!(!toggles.room_centre_patrol);
        toggles.room_centre_patrol = true;
        live_rules(&toggles, None, &[]).apply(&mut sim);
        assert_eq!(six(&sim), [false, false, true, false, true, false]);
        // And they leave the other rules as they were
        assert!(live_rules(&toggles, None, &[]).plan_execution && live_rules(&toggles, None, &[]).aim_at_seen_part);
    }

    #[test]
    fn the_analog_walk_is_off_until_the_setting_turns_it_on() {
        let (mut sim, _) = demo_squad_sim();
        let mut toggles = Toggles::new(&Args::default(), 0);
        assert!(!live_rules(&toggles, None, &[]).analog_walk);
        live_rules(&toggles, None, &[]).apply(&mut sim);
        assert!(!sim.analog_walk);
        toggles.pad_analog_walk = true;
        live_rules(&toggles, None, &[]).apply(&mut sim);
        assert!(sim.analog_walk);
    }

    #[test]
    fn elite_turns_the_tactical_maps_and_free_doors_on() {
        let (mut sim, _) = demo_squad_sim();
        let mut toggles = Toggles::new(&Args::default(), 0);
        let mut squad = Squad::new(None);
        set_team_ai(&mut squad, &toggles, 3);
        assert!(!squad.tactical_on && squad.ai == RainbowAi::Original);
        live_rules(&toggles, Some(&squad), &[]).apply(&mut sim);
        assert!(!sim.free_doors);
        toggles.rainbow_ai = "elite";
        set_team_ai(&mut squad, &toggles, 3);
        assert!(squad.tactical_on && squad.ai == RainbowAi::Elite);
        let rules = live_rules(&toggles, Some(&squad), &[]);
        assert!(rules.rainbow_ai_elite);
        assert!(rules.original_brain);
        assert!(rules.fear_and_stealth);
        assert!(rules.team_search && rules.ladder_walls);
        rules.apply(&mut sim);
        assert!(sim.free_doors);
        // No team: nothing of it
        assert!(!live_rules(&toggles, None, &[]).rainbow_ai_elite);
        // Back: the maps go with the setting, the doors are as before
        toggles.rainbow_ai = "original";
        set_team_ai(&mut squad, &toggles, 3);
        assert!(!squad.tactical_on);
        live_rules(&toggles, Some(&squad), &[]).apply(&mut sim);
        assert!(!sim.free_doors);
        // The tactical maps setting alone still turns them on
        toggles.tactical_maps = true;
        set_team_ai(&mut squad, &toggles, 3);
        assert!(squad.tactical_on && squad.ai == RainbowAi::Original);
    }

    #[test]
    fn walks_unless_speed_is_held() {
        let mut latch = false;
        assert!(!running(false, &mut latch, true, false, false));
        assert!(running(true, &mut latch, true, false, false));
        assert!(!running(true, &mut latch, true, true, false), "aiming walks");
    }

    #[test]
    fn always_run_turns_the_run_key_round_for_the_player_and_aiming_still_walks() {
        let mut latch = false;
        assert!(running(false, &mut latch, true, false, true), "runs with no key held");
        assert!(!running(true, &mut latch, true, false, true), "the run key walks");
        assert!(!running(false, &mut latch, true, true, true), "aiming walks");
        assert!(running(false, &mut latch, false, false, true), "and starts running when it moves");
    }

    #[test]
    fn a_pad_click_latches_until_stopping_or_aiming() {
        let mut latch = true;
        assert!(running(false, &mut latch, true, false, false));
        assert!(running(false, &mut latch, true, false, false));
        assert!(!running(false, &mut latch, false, false, false));
        assert!(!running(false, &mut latch, true, false, false), "stopping cleared it");
        let mut latch = true;
        assert!(!running(false, &mut latch, true, true, false));
        assert!(!latch);
    }

    // Without gun handling the presses are worked on the man at once, a hold's press stepping the cycle as it did; the edges of a game with it wait for
    // their ticks (`Pressed::take_zoom_edge`)
    #[test]
    fn without_gun_handling_scope_presses_are_worked_at_once() {
        let (mut sim, me) = demo_squad_sim();
        sim.weapon_zooms = true;
        sim.zoom_steps = true;
        sim.gun_handling = false;
        let mut pressed = Pressed::default();
        pressed.zoom_edge(rogue_reborn::sim::ZOOM_FIRST);
        apply_zoom_actions(&mut sim, me, &mut pressed, false);
        assert!(!pressed.zoom_first && pressed.zoom_log.is_empty(), "taken, the log with it");
    }

    // A press and a release in one frame show the zoom for that frame and the release waits for the next, in a game without gun handling (a
    // scene of before it): the frame that follows must not forget it
    #[test]
    fn a_deferred_scope_release_survives_the_next_frames_forgetting_review() {
        let g = std::path::Path::new("data/kit/pw_psg1.wpn");
        if !g.exists() {
            return;
        }
        let gun = std::rc::Rc::new(rogue_reborn::weapon::read(g).unwrap());
        let (mut sim, me) = demo_squad_sim();
        sim.weapon_zooms = true;
        sim.gun_handling = false;
        sim.arm(me, &[(gun, 2)]);
        let mut pressed = Pressed::default();
        pressed.zoom_edge(rogue_reborn::sim::ZOOM_STEP);
        pressed.zoom_edge(rogue_reborn::sim::ZOOM_RELEASE);
        forget_zoom_edges(&mut pressed, false, false, false);
        apply_zoom_actions(&mut sim, me, &mut pressed, false);
        assert!(sim.target_magnification(me) > 1.0, "the press shows for its frame");
        // The next frame
        forget_zoom_edges(&mut pressed, false, false, false);
        apply_zoom_actions(&mut sim, me, &mut pressed, false);
        assert_eq!(sim.target_magnification(me), 1.0, "and the release drops it on the next");
        // With gun handling a replay forgets the edges
        pressed.zoom_edge(rogue_reborn::sim::ZOOM_IN);
        forget_zoom_edges(&mut pressed, true, true, false);
        assert_eq!(pressed.take_zoom_edge(), 0);
    }

    #[test]
    fn zoom_step_actions_are_drained_while_observing() {
        let (mut sim, me) = demo_squad_sim();
        sim.weapon_zooms = true;
        sim.zoom_steps = true;
        let mut pressed = Pressed::default();
        pressed.zoom_in = true;
        apply_zoom_actions(&mut sim, me, &mut pressed, true);
        assert!(!pressed.zoom_in, "zoom_in must be drained while observing");
        pressed.zoom_out = true;
        apply_zoom_actions(&mut sim, me, &mut pressed, true);
        assert!(!pressed.zoom_out, "zoom_out must be drained while observing");
    }
}

// When the body of the player's fallen operative is down: the end of its death motion (see
// death_view.rs). None while they stand. Without the motions loaded it is down at once.
pub fn fallen_at(sim: &sim::Sim, slot: usize) -> Option<f32> {
    let p = sim.players.get(slot)?;
    p.respawn_at?;
    let hit = p.hit?;
    let frames = sim.characters.as_ref().and_then(|c| c.frames_of(hit.motion)).unwrap_or(0.0);
    Some(death_view::fallen_at(hit.start, frames))
}
