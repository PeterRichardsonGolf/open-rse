//! The sounds an operative's own body and gear make as he plays: his gun's full-auto loop and the
//! sound that ends it, his reloads, the night-vision clicks, and (the player's man only) his change
//! of guns. The same for the man a player
//! plays, an operative the AI plays and the man watched: each frame `Foley::frame` says what starts
//! and stops, and for whom; the game plays the player's own unplaced and everyone else's where he is.

use std::collections::{HashMap, HashSet};

use crate::body_fall::Who;
use crate::sim::Sim;

/// The full-auto loop and its end of a gun with no file (the MP5K's)
pub const NO_WEAPON_LOOP: &str = "C_SB5KB.WAV";
pub const NO_WEAPON_LOOP_END: &str = "C_SB5KR.WAV";
/// The reload of a gun whose file names none
pub const NO_WEAPON_RELOAD: &str = "C_SBMAG1.WAV";
/// The priority of a reload: the man a player plays, and anyone else
pub const OWN_RELOAD_PRIORITY: u8 = 9;
pub const RELOAD_PRIORITY: u8 = 4;
/// The night-vision clicks of the man a player plays, and their priority
pub const NIGHT_ON: &str = "E_NVON.WAV";
pub const NIGHT_OFF: &str = "E_NVOFF.WAV";
pub const NIGHT_PRIORITY: u8 = 4;

/// The player's man puts a gun away or takes one out: a pistol, any other gun, and the priority
pub const PISTOL_SWITCH: &str = "C_psupdn.wav";
pub const LONG_GUN_SWITCH: &str = "C_lgupdn.wav";
pub const SWITCH_PRIORITY: u8 = 1;

/// The priority of the sound of a burst's spent cases
pub const SPENT_CASE_PRIORITY: u8 = 1;

/// Whether spent cases are heard on a floor of this material: concrete, metal and asphalt
pub fn case_rings(material: Option<u32>) -> bool {
    matches!(material, Some(1 | 3 | 4))
}

/// What the foley of a frame asks for
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cue {
    /// The full-auto loop of the gun of the man in `slot` starts
    LoopStart { slot: usize, name: String },
    /// It stops, then plays `end` when it has one
    LoopStop { slot: usize, end: Option<String> },
    /// A sound of the man in `slot` plays once, at `priority`
    Play { slot: usize, name: String, priority: u8 },
}

/// A full-auto loop running: its sound and when it started (game time)
#[derive(Clone, Debug)]
struct Running {
    name: String,
    since: f32,
}

/// What the foley remembers from frame to frame
#[derive(Clone, Debug, Default)]
pub struct Foley {
    loops: HashMap<usize, Running>,
    /// The loops let go for their length while the trigger is still held: they wait for it to be let go
    cut: HashSet<usize>,
    reloading: Vec<bool>,
    /// The man a player plays and whether his night vision was on, a frame ago
    night: Option<(usize, bool)>,
    /// The man the player plays, a frame ago: which of his guns was in his hand and its sound
    /// (none: something else was)
    in_hand: Option<(usize, Option<(usize, &'static str)>)>,
    /// The sound of the gun he is taking out, and when it is up
    rising: Option<(f32, &'static str)>,
    /// The man who fired last and his weapon's spent case sound, until it has been played
    fired: Option<(Who, Option<String>)>,
}

impl Foley {
    /// The cues of a frame at game time `now`, with `me` the player's slot; under a menu
    /// (`showing`) the loops stop with no end sound. Online (not `alone`) the snapshot carries no
    /// other player's gun: only the player's own slot has its loop and reloads.
    pub fn frame(&mut self, sim: &Sim, me: usize, now: f32, showing: bool, alone: bool) -> Vec<Cue> {
        let slots: Vec<usize> = if alone { (0..sim.players.len()).collect() } else { (me..me + 1).filter(|&s| s < sim.players.len()).collect() };
        let mut cues = Vec::new();
        self.switches(sim, me, now, &mut cues);
        self.reloads(sim, me, &slots, &mut cues);
        self.night_vision(sim, me, &mut cues);
        self.gun_loops(sim, &slots, now, showing, &mut cues);
        cues
    }

    /// `who` fired; `case` is the spent case sound of his weapon, when it has one
    pub fn fired(&mut self, who: Who, case: Option<String>) {
        self.fired = Some((who, case));
    }

    /// The sound of the spent cases, when it is due: once after a burst, or several men's, as
    /// soon as no gun is heard (`gun_heard`), for the man who fired last
    pub fn spent_case(&mut self, gun_heard: bool) -> Option<(Who, String)> {
        if gun_heard {
            return None;
        }
        self.fired.take().and_then(|(who, case)| Some((who, case?)))
    }

    /// The loop the gun of the man in `slot` is running, if it is
    pub fn loop_of(&self, slot: usize) -> Option<&str> {
        self.loops.get(&slot).map(|r| r.name.as_str())
    }

    /// The player's man changing guns: the old one's sound as it goes, the new one's once it is
    /// drawn. A grenade or a gadget in the hand is no gun and has none. No other man has either.
    fn switches(&mut self, sim: &Sim, me: usize, now: f32, cues: &mut Vec<Cue>) {
        // Only the man a player controls: watching, his body is the AI's
        let Some(p) = sim.players.get(me).filter(|p| p.active && p.respawn_at.is_none() && is_own(sim, me, me)) else {
            (self.in_hand, self.rising) = (None, None);
            return;
        };
        let gun = p.arms.weapon().filter(|_| !p.equipped_grenade && !sim.gadgets.in_hand(me))
            .map(|w| (p.arms.current, if w.class == "pistol" { PISTOL_SWITCH } else { LONG_GUN_SWITCH }));
        let play = |name: &str| Cue::Play { slot: me, name: name.to_string(), priority: SWITCH_PRIORITY };
        if let Some((_, was)) = self.in_hand.filter(|&(slot, was)| slot == me && was != gun) {
            cues.extend(was.map(|(_, name)| play(name)));
            self.rising = gun.map(|(_, name)| (p.arms.draw_until, name));
        } else if self.in_hand.is_some_and(|(slot, _)| slot != me) {
            self.rising = None;
        }
        self.in_hand = Some((me, gun));
        if let Some((_, name)) = self.rising.filter(|&(up, _)| now >= up) {
            cues.push(play(name));
            self.rising = None;
        }
    }

    /// Each man's reload sounds as it starts
    fn reloads(&mut self, sim: &Sim, me: usize, slots: &[usize], cues: &mut Vec<Cue>) {
        self.reloading.resize(sim.players.len(), false);
        for &slot in slots {
            let p = &sim.players[slot];
            let now = p.reload_until.is_some();
            if now && !self.reloading[slot] {
                let name = p.arms.weapon().and_then(|w| w.mag_sound.clone()).unwrap_or_else(|| NO_WEAPON_RELOAD.to_string());
                let priority = if is_own(sim, me, slot) { OWN_RELOAD_PRIORITY } else { RELOAD_PRIORITY };
                cues.push(Cue::Play { slot, name, priority });
            }
            self.reloading[slot] = now;
        }
    }

    /// The clicks of the night vision the man a player controls turns on or off: not while he
    /// watches, when his own body is the AI's
    fn night_vision(&mut self, sim: &Sim, me: usize, cues: &mut Vec<Cue>) {
        let on = sim.gadgets.night(me);
        let controlled = sim.players.get(me).is_some_and(|p| p.controlled);
        if controlled && is_own(sim, me, me) && self.night.is_some_and(|(slot, was)| slot == me && was != on) {
            let name = if on { NIGHT_ON } else { NIGHT_OFF };
            cues.push(Cue::Play { slot: me, name: name.to_string(), priority: NIGHT_PRIORITY });
        }
        self.night = Some((me, on));
    }

    /// The full-auto loop of every man firing on auto: it starts with the trigger and stops when
    /// the trigger is let go, with the gun's end sound; one that has played its length
    /// (`sound::loop_expired`) stops with none and waits for the trigger to be let go
    fn gun_loops(&mut self, sim: &Sim, slots: &[usize], now: f32, showing: bool, cues: &mut Vec<Cue>) {
        let wants: HashMap<usize, String> = if showing {
            HashMap::new()
        } else {
            slots.iter().filter_map(|&slot| gun_loop(sim, slot).map(|l| (slot, l))).collect()
        };
        let mut held: Vec<usize> = self.loops.keys().copied().collect();
        held.sort_unstable();
        for slot in held {
            match wants.get(&slot) {
                None => {
                    self.loops.remove(&slot);
                    let end = if showing { None } else { gun_loop_end(sim, slot) };
                    cues.push(Cue::LoopStop { slot, end });
                }
                Some(_) if crate::sound::loop_expired(&self.loops[&slot].name, now - self.loops[&slot].since) => {
                    self.loops.remove(&slot);
                    self.cut.insert(slot);
                    cues.push(Cue::LoopStop { slot, end: None });
                }
                Some(_) => {}
            }
        }
        self.cut.retain(|slot| wants.contains_key(slot));
        let mut starts: Vec<(&usize, &String)> = wants.iter().filter(|(slot, _)| !self.loops.contains_key(slot) && !self.cut.contains(slot)).collect();
        starts.sort_unstable_by_key(|(slot, _)| **slot);
        for (&slot, name) in starts {
            self.loops.insert(slot, Running { name: name.clone(), since: now });
            cues.push(Cue::LoopStart { slot, name: name.clone() });
        }
    }
}

/// Whether the man in `slot` is the player's own, heard unplaced and at his own priority: the
/// player's slot, unless he is watching and the AI plays his body
pub fn is_own(sim: &Sim, me: usize, slot: usize) -> bool {
    slot == me && sim.players.get(me).is_some_and(|p| !p.ai_played)
}

/// Whether `name` is a sound `gun` fires with: its shot, its burst, its loop or the loop's end
pub fn is_gun_line(gun: &crate::weapon::Weapon, name: &str) -> bool {
    [&gun.sound, &gun.burst_sound, &gun.auto_sound, &gun.end_sound].into_iter().flatten().any(|line| line.eq_ignore_ascii_case(name))
}

/// The loop the gun of the man in `slot` runs now: only while he fires on full auto, with a gun
/// that has one (a gun with no file runs the MP5K's)
fn gun_loop(sim: &Sim, slot: usize) -> Option<String> {
    if !sim.firing(slot) {
        return None;
    }
    let p = &sim.players[slot];
    match p.arms.weapon() {
        Some(w) if p.arms.mode() == Some(crate::weapon::Mode::Auto) => w.auto_sound.clone(),
        Some(_) => None,
        None => Some(NO_WEAPON_LOOP.to_string()),
    }
}

/// The end sound of the loop of the gun in the hand of the man in `slot`, when it is on full auto
fn gun_loop_end(sim: &Sim, slot: usize) -> Option<String> {
    let p = sim.players.get(slot)?;
    match p.arms.weapon() {
        Some(w) if p.arms.mode() == Some(crate::weapon::Mode::Auto) => w.end_sound.clone(),
        Some(_) => None,
        None => Some(NO_WEAPON_LOOP_END.to_string()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::collision::{CollisionWorld, Params};
    use crate::sim::{Config, Event, Input, TICK};
    use crate::weapon::Mode;
    use std::rc::Rc;

    /// A gun with every way of firing, whose sound lines are s (single), 3 (burst), b (auto), r
    /// (the auto's end) and m (the reload)
    fn wpn() -> Rc<crate::weapon::Weapon> {
        let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
        Rc::new(crate::weapon::parse(text).unwrap())
    }

    /// The demo room with the player in slot 0 and an operative the AI plays in slot 1, both armed
    /// with `wpn`, his gun in `mode`
    fn squad(mode: Mode) -> Sim {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim.add_player([100.0, 0.0, -350.0]);
        sim.arm(0, &[(wpn(), 2)]);
        sim.arm(1, &[(wpn(), 2)]);
        sim.players[1].ai_played = true;
        sim.players[1].arms.held[0].mode = mode;
        sim
    }

    /// The game played alone, where every man's guns are known
    const ALONE: bool = true;

    fn standing() -> Input {
        Input::default()
    }

    fn firing() -> Input {
        Input { fire: true, ..Input::default() }
    }

    fn watching() -> Input {
        Input { observer: Some([0.0, 100.0, -500.0]), ..Input::default() }
    }

    /// Runs `seconds` of ticks with these inputs, giving the frames' cues
    fn play(sim: &mut Sim, foley: &mut Foley, inputs: &[Input], seconds: f32) -> Vec<Cue> {
        let mut cues = Vec::new();
        for _ in 0..(seconds / TICK).round() as usize {
            sim.tick(inputs, TICK);
            cues.extend(foley.frame(sim, 0, sim.time, false, ALONE));
        }
        cues
    }

    /// What each shot of the man in `slot` sounds as, asked as the game asks: after the tick it was fired in
    fn heard(sim: &mut Sim, inputs: &[Input], seconds: f32, slot: usize) -> Vec<Option<String>> {
        let mut out = Vec::new();
        for _ in 0..(seconds / TICK).round() as usize {
            let events = sim.tick(inputs, TICK);
            out.extend(events.iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).map(|e| sim.heard_shot(e, 0, true).map(|(n, _)| n)));
        }
        out
    }

    // Every shooter's gun sounds by its mode as the player's does: single shots play the first
    // line each, a burst the second with its first round, full auto none (the loop plays it)
    #[test]
    fn an_ai_mans_shots_sound_by_the_mode_of_his_gun_as_the_players_do() {
        let mut sim = squad(Mode::Auto);
        let auto = heard(&mut sim, &[standing(), firing()], 0.5, 1);
        assert!(!auto.is_empty() && auto.iter().all(Option::is_none), "{auto:?}");

        let mut sim = squad(Mode::Burst);
        let burst = heard(&mut sim, &[standing(), firing()], 0.5, 1);
        assert_eq!(burst, vec![Some("3.wav".to_string()), None, None]);

        let mut sim = squad(Mode::Single);
        assert_eq!(heard(&mut sim, &[standing(), firing()], 0.5, 1), vec![Some("s.wav".to_string())]);
    }

    // An operative the AI plays runs the full-auto loop while he fires, and when he stops it ends
    // with the gun's end sound, as the player's gun does
    #[test]
    fn an_ai_man_on_auto_runs_the_loop_and_ends_it_with_the_end_sound() {
        let mut sim = squad(Mode::Auto);
        let mut foley = Foley::default();
        let cues = play(&mut sim, &mut foley, &[standing(), firing()], 0.5);
        assert_eq!(cues, vec![Cue::LoopStart { slot: 1, name: "b.wav".to_string() }]);
        let cues = play(&mut sim, &mut foley, &[standing(), standing()], 0.2);
        assert_eq!(cues, vec![Cue::LoopStop { slot: 1, end: Some("r.wav".to_string()) }]);
    }

    // The man watched is one the AI plays: his loop is the same, and the player watching has none
    #[test]
    fn a_watched_man_on_auto_runs_the_loop_and_ends_it_with_the_end_sound() {
        let mut sim = squad(Mode::Auto);
        let mut foley = Foley::default();
        let cues = play(&mut sim, &mut foley, &[watching(), firing()], 0.5);
        assert_eq!(cues, vec![Cue::LoopStart { slot: 1, name: "b.wav".to_string() }]);
        let cues = play(&mut sim, &mut foley, &[watching(), standing()], 0.2);
        assert_eq!(cues, vec![Cue::LoopStop { slot: 1, end: Some("r.wav".to_string()) }]);
    }

    // The player's own loop goes the same way
    #[test]
    fn the_players_gun_on_auto_runs_the_loop_and_ends_it() {
        let mut sim = squad(Mode::Auto);
        let mut foley = Foley::default();
        let cues = play(&mut sim, &mut foley, &[firing(), standing()], 0.5);
        assert_eq!(cues, vec![Cue::LoopStart { slot: 0, name: "b.wav".to_string() }]);
        let cues = play(&mut sim, &mut foley, &[standing(), standing()], 0.2);
        assert_eq!(cues, vec![Cue::LoopStop { slot: 0, end: Some("r.wav".to_string()) }]);
    }

    // Single shots and bursts have no loop and no end sound
    #[test]
    fn single_shots_and_bursts_run_no_loop() {
        for mode in [Mode::Single, Mode::Burst] {
            let mut sim = squad(mode);
            let mut foley = Foley::default();
            let mut cues = play(&mut sim, &mut foley, &[standing(), firing()], 0.5);
            cues.extend(play(&mut sim, &mut foley, &[standing(), standing()], 0.2));
            assert!(cues.is_empty(), "{mode:?}: {cues:?}");
        }
    }

    // A loop that has played its length while the trigger is still held stops with no end sound,
    // and does not start again until the trigger has been let go
    #[test]
    fn a_loop_let_go_for_its_length_stops_without_its_end_and_waits_for_the_trigger() {
        let mut sim = squad(Mode::Auto);
        sim.players[1].gun_trigger = true;
        let mut foley = Foley::default();
        let mut cues = Vec::new();
        for t in [0.0, 1.0, 4.0, 4.5] {
            cues.extend(foley.frame(&sim, 0, t, false, ALONE));
        }
        assert_eq!(cues, vec![Cue::LoopStart { slot: 1, name: "b.wav".to_string() }, Cue::LoopStop { slot: 1, end: None }]);
        sim.players[1].gun_trigger = false;
        assert!(foley.frame(&sim, 0, 5.0, false, ALONE).is_empty());
        sim.players[1].gun_trigger = true;
        assert_eq!(foley.frame(&sim, 0, 5.1, false, ALONE), vec![Cue::LoopStart { slot: 1, name: "b.wav".to_string() }]);
    }

    // Under a menu the loops stop with no end sound
    #[test]
    fn a_menu_stops_the_loops_without_their_end() {
        let mut sim = squad(Mode::Auto);
        sim.players[1].gun_trigger = true;
        let mut foley = Foley::default();
        assert_eq!(foley.frame(&sim, 0, 0.0, false, ALONE), vec![Cue::LoopStart { slot: 1, name: "b.wav".to_string() }]);
        assert_eq!(foley.frame(&sim, 0, 0.1, true, ALONE), vec![Cue::LoopStop { slot: 1, end: None }]);
        assert!(foley.frame(&sim, 0, 0.2, true, ALONE).is_empty());
    }

    // Every man's reload sounds as it starts: the player's at priority 9, anyone else's at 4
    #[test]
    fn a_reload_sounds_for_every_man_the_players_at_9_and_a_teammates_at_4() {
        let mut sim = squad(Mode::Auto);
        let mut foley = Foley::default();
        assert!(foley.frame(&sim, 0, 0.0, false, ALONE).is_empty());
        sim.players[1].reload_until = Some(3.0);
        assert_eq!(foley.frame(&sim, 0, 0.1, false, ALONE), vec![Cue::Play { slot: 1, name: "m.wav".to_string(), priority: RELOAD_PRIORITY }]);
        assert!(foley.frame(&sim, 0, 0.2, false, ALONE).is_empty(), "once, as it starts");
        sim.players[0].reload_until = Some(3.0);
        assert_eq!(foley.frame(&sim, 0, 0.3, false, ALONE), vec![Cue::Play { slot: 0, name: "m.wav".to_string(), priority: OWN_RELOAD_PRIORITY }]);
        assert_eq!((OWN_RELOAD_PRIORITY, RELOAD_PRIORITY), (9, 4));
    }

    // The night-vision clicks are the controlled man's only: not an AI man's, not while watching,
    // and not for the state the mission starts in
    #[test]
    fn night_vision_clicks_only_for_the_man_a_player_controls() {
        let mut sim = squad(Mode::Auto);
        sim.gadgets.loadout(0).toggle_night();
        let mut foley = Foley::default();
        assert!(foley.frame(&sim, 0, 0.0, false, ALONE).is_empty(), "no click for how it starts");
        sim.gadgets.loadout(0).toggle_night();
        assert_eq!(foley.frame(&sim, 0, 0.1, false, ALONE), vec![Cue::Play { slot: 0, name: NIGHT_OFF.to_string(), priority: NIGHT_PRIORITY }]);
        sim.gadgets.loadout(0).toggle_night();
        assert_eq!(foley.frame(&sim, 0, 0.2, false, ALONE), vec![Cue::Play { slot: 0, name: NIGHT_ON.to_string(), priority: NIGHT_PRIORITY }]);
        sim.gadgets.loadout(1).toggle_night();
        assert!(foley.frame(&sim, 0, 0.3, false, ALONE).is_empty(), "an AI man's makes none");
    }

    // Online the snapshot carries no other player's gun or reload: their shots keep the gun's
    // own sound each (the default shot with no gun) and nothing loops or reloads for them; the
    // player's own gun goes by its mode as alone
    #[test]
    fn online_the_others_keep_their_shot_sound_each_and_get_no_loop_or_reload() {
        let mut sim = squad(Mode::Auto);
        let heard = |sim: &mut Sim, inputs: &[Input], slot: usize| -> Vec<Option<String>> {
            let mut out = Vec::new();
            for _ in 0..(0.5 / TICK).round() as usize {
                let events = sim.tick(inputs, TICK);
                out.extend(events.iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).map(|e| sim.heard_shot(e, 0, false).map(|(n, _)| n)));
            }
            out
        };
        let other = heard(&mut sim, &[standing(), firing()], 1);
        assert!(!other.is_empty() && other.iter().all(|n| n.as_deref() == Some("s.wav")), "{other:?}");
        let mine = heard(&mut sim, &[firing(), standing()], 0);
        assert!(!mine.is_empty() && mine.iter().all(Option::is_none), "{mine:?}");
        sim.players[1].arms = Default::default();
        let bare = heard(&mut sim, &[standing(), firing()], 1);
        assert!(!bare.is_empty() && bare.iter().all(|n| n.as_deref() == Some("C_SB5KS.WAV")), "{bare:?}");

        let mut sim = squad(Mode::Auto);
        let mut foley = Foley::default();
        sim.players[1].gun_trigger = true;
        sim.players[1].reload_until = Some(3.0);
        assert!(foley.frame(&sim, 0, 0.0, false, false).is_empty(), "no loop and no reload for another online");
        sim.players[0].gun_trigger = true;
        assert_eq!(foley.frame(&sim, 0, 0.1, false, false), vec![Cue::LoopStart { slot: 0, name: "b.wav".to_string() }]);
    }

    // A rifle and a pistol in the hands of the man `slot`
    pub(crate) fn two_guns(sim: &mut Sim, slot: usize) {
        let pistol = {
            let mut w = (*wpn()).clone();
            (w.hold, w.class) = ("pistol".to_string(), "pistol".to_string());
            Rc::new(w)
        };
        sim.arm(slot, &[(wpn(), 2), (pistol, 2)]);
    }

    fn switched(sim: &mut Sim, slot: usize) {
        let (now, fresh) = (sim.time, sim.gun_handling);
        assert!(sim.players[slot].switch_gun(now, fresh));
    }

    fn lg() -> Cue {
        Cue::Play { slot: 0, name: LONG_GUN_SWITCH.to_string(), priority: SWITCH_PRIORITY }
    }

    fn ps() -> Cue {
        Cue::Play { slot: 0, name: PISTOL_SWITCH.to_string(), priority: SWITCH_PRIORITY }
    }

    // One sound as the old gun goes down and one as the new one is up, each by its own gun
    #[test]
    fn a_change_of_guns_sounds_for_the_old_one_and_then_for_the_new_one() {
        let mut sim = squad(Mode::Auto);
        two_guns(&mut sim, 0);
        let mut foley = Foley::default();
        assert!(play(&mut sim, &mut foley, &[standing(), standing()], 0.2).is_empty(), "none for the gun he starts with");
        switched(&mut sim, 0);
        assert_eq!(play(&mut sim, &mut foley, &[standing(), standing()], 0.3), vec![lg()]);
        assert_eq!(play(&mut sim, &mut foley, &[standing(), standing()], 0.5), vec![ps()]);
        switched(&mut sim, 0);
        assert_eq!(play(&mut sim, &mut foley, &[standing(), standing()], 0.8), vec![ps(), lg()]);
        assert_eq!((LONG_GUN_SWITCH, PISTOL_SWITCH, SWITCH_PRIORITY), ("C_lgupdn.wav", "C_psupdn.wav", 1));
    }

    // To a grenade only the gun is put away, and from it only the gun is taken out
    #[test]
    fn gear_that_is_no_gun_makes_none() {
        let mut sim = squad(Mode::Auto);
        two_guns(&mut sim, 0);
        let mut foley = Foley::default();
        foley.frame(&sim, 0, 0.0, false, ALONE);
        sim.players[0].equipped_grenade = true;
        assert_eq!(foley.frame(&sim, 0, 1.0, false, ALONE), vec![lg()]);
        assert!(foley.frame(&sim, 0, 2.0, false, ALONE).is_empty());
        sim.players[0].equipped_grenade = false;
        assert_eq!(foley.frame(&sim, 0, 3.0, false, ALONE), vec![lg()]);
    }

    // Watched from the same slot, the AI has his body: the draw that waits is let go, and its changes make none
    #[test]
    fn a_man_the_ai_takes_over_makes_no_switch_sound_even_one_that_waited() {
        let mut sim = squad(Mode::Auto);
        two_guns(&mut sim, 0);
        let mut foley = Foley::default();
        foley.frame(&sim, 0, 0.0, false, ALONE);
        sim.players[0].arms.draw_until = 1.0;
        switched(&mut sim, 0);
        assert_eq!(foley.frame(&sim, 0, 0.1, false, ALONE).len(), 1, "the old one goes down");
        sim.players[0].ai_played = true;
        assert!(foley.frame(&sim, 0, 2.0, false, ALONE).is_empty());
        switched(&mut sim, 0);
        assert!(foley.frame(&sim, 0, 3.0, false, ALONE).is_empty());
    }

    #[test]
    fn the_switch_sound_goes_by_the_weapons_class_not_its_grip() {
        let mut sim = squad(Mode::Auto);
        let mut launcher = (*wpn()).clone();
        (launcher.class, launcher.hold) = ("grenade launcher".to_string(), "pistol".to_string());
        sim.arm(0, &[(wpn(), 2), (Rc::new(launcher), 2)]);
        let mut foley = Foley::default();
        foley.frame(&sim, 0, 0.0, false, ALONE);
        switched(&mut sim, 0);
        let names: Vec<String> = foley.frame(&sim, 0, 9.0, false, ALONE).into_iter().filter_map(|c| match c { Cue::Play { name, .. } => Some(name), _ => None }).collect();
        assert!(!names.is_empty() && names.iter().all(|n| n == LONG_GUN_SWITCH), "{names:?}");
    }

    #[test]
    fn a_guns_lines_are_its_shot_burst_loop_and_end() {
        let gun = wpn();
        for name in ["s.wav", "3.WAV", "b.wav", "r.wav"] {
            assert!(is_gun_line(&gun, name), "{name}");
        }
        assert!(!is_gun_line(&gun, "m.wav"));
    }

    // No other man makes it: not a teammate, and not the man watched
    #[test]
    fn a_teammates_change_of_guns_makes_no_sound() {
        let mut sim = squad(Mode::Auto);
        two_guns(&mut sim, 1);
        let mut foley = Foley::default();
        play(&mut sim, &mut foley, &[watching(), standing()], 0.2);
        switched(&mut sim, 1);
        assert!(play(&mut sim, &mut foley, &[watching(), standing()], 0.8).is_empty());
    }

    // One sound for a burst: of the man who fired last, once no gun is heard any more
    #[test]
    fn a_burst_leaves_one_spent_case_sound_after_the_guns_fall_quiet() {
        let mut foley = Foley::default();
        for _ in 0..10 {
            foley.fired(Who::Player(0), Some("sh.wav".to_string()));
            assert_eq!(foley.spent_case(true), None);
        }
        assert_eq!(foley.spent_case(false), Some((Who::Player(0), "sh.wav".to_string())));
        assert_eq!(foley.spent_case(false), None);
        // Two men in turn: one sound, the last one's
        foley.fired(Who::Player(1), Some("a.wav".to_string()));
        foley.fired(Who::Npc(3), Some("b.wav".to_string()));
        assert_eq!(foley.spent_case(false), Some((Who::Npc(3), "b.wav".to_string())));
        // The last man's weapon has no sixth sound (a shotgun): none at all
        foley.fired(Who::Player(1), Some("a.wav".to_string()));
        foley.fired(Who::Npc(3), None);
        assert_eq!(foley.spent_case(false), None);
    }

    // Heard on concrete, metal and asphalt, and on no other floor
    #[test]
    fn a_spent_case_sounds_on_a_hard_floor_only() {
        let heard: Vec<u32> = (0..22).filter(|&m| case_rings(Some(m))).collect();
        assert_eq!(heard, [1, 3, 4]);
        assert!(!case_rings(None));
        assert_eq!(SPENT_CASE_PRIORITY, 1);
    }
}
