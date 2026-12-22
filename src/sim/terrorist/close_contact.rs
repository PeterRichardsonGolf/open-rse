//! A terrorist at its post in cl01's library (room 304) and a player running past a couple of
//! metres away, at the places a played game had them: the bookcase between them hides the player
//! but for a moment, and a moment is shorter than the terrorist's pause before its first shot.

use super::*;
use crate::recording::Rules;
use crate::sim::Sim;

/// The terrorist's feet at its post: it stood there the whole game
const POST: V3 = [24976.0, 33337.0, 33074.0];
/// Where the player stood with nothing between them, west of the bookcase's end
const OPEN: V3 = [24774.0, 33337.0, 32919.0];
/// Where the player and his teammate stood behind the bookcase that stands just south of the post
const BEHIND: [V3; 2] = [[25018.0, 33337.0, 32881.0], [24909.0, 33337.0, 32874.0]];

/// cl01's hostage rescue at medium with the rules a game played alone has; one of its terrorists
/// armed with an AK-47 stands at `POST` with no plan of its own (as a hunt's do), alert, facing
/// `OPEN`; a player stands at `player`. None without the game's data.
fn library(player: V3) -> Option<(Sim, usize)> {
    let map = "data/map/cl01/cl01.map";
    let model = "data/character/team_hrt/blue_M_a.CRP";
    let mission = "data/mission/cl01_hrcMed.mdf";
    if [map, model, mission].iter().any(|f| !std::path::Path::new(f).exists()) {
        eprintln!("SKIPPED: no game data");
        return None;
    }
    let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: Some(mission.to_string()), respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).ok()?;
    Rules {
        smart_aim: true, terrorist_doors: true, fear_and_stealth: true, team_search: true, ladder_walls: true, plan_execution: true,
        aim_at_seen_part: true, difficulty_skills: true, armour_damage: true, heard_look: true, rooms_fully_seen: true,
        terrorist_barks: true, original_hearing: true, heard_reaction: true, original_terrorists: true, fear_reactions: true,
        operative_sight: true, room_starts: true, lost_target: true, stun_reaction: true, leader_carries: true, original_flash: true, thrown_collision: true, player_bodies: true, ladder_run: true, original_brain: true,
        ..Rules::default()
    }.apply(&mut sim);
    sim.god = true;
    let ak = |n: &crate::sim::characters::Npc| n.mind.is_some()
        && n.weapon.and_then(|w| sim.characters.as_ref()?.weapons.get(w)).is_some_and(|w| w.0.eq_ignore_ascii_case("tw_ak47.wpn"));
    let mut n = sim.npcs.iter().find(|n| ak(n))?.clone();
    let lift = n.pos[1] - n.floor;
    (n.pos, n.floor, n.stance) = ([POST[0], POST[1] + lift, POST[2]], POST[1], Some(Stance::Stand));
    n.yaw = (OPEN[0] - POST[0]).atan2(OPEN[2] - POST[2]).to_degrees();
    let team = n.mind.as_ref()?.team;
    let mut mind = n.mind.take()?.with_orders(team, Rc::new(Orders::default()));
    (mind.alertness, mind.awareness) = (Alertness::Alert, 2);
    n.mind = Some(mind);
    sim.npcs = vec![n];
    let slot = sim.add_player(player)?;
    Some((sim, slot))
}

/// The terrorist's eye at its post, and its rooms
fn eye(sim: &Sim) -> (V3, Vec<u32>) {
    let n = &sim.npcs[0];
    ([n.pos[0], n.floor + sim.world.params().eye_height, n.pos[2]], sim.line_rooms([n.pos[0], n.floor, n.pos[2]], None))
}

/// Ticks `seconds` with player `slot` standing at `at`, and how many shots the terrorist fired
fn stand(sim: &mut Sim, slot: usize, at: V3, seconds: f32) -> usize {
    let still = crate::sim::Input::default();
    let mut shots = 0;
    for _ in 0..(seconds / crate::sim::TICK).round() as usize {
        sim.players[slot].player.pos = at;
        shots += sim.tick(&[still], crate::sim::TICK).iter().filter(|e| matches!(e, crate::sim::Event::CharacterShot { .. })).count();
    }
    shots
}

// The library's bookcase south of the post, 200 units tall, hides from it both places the
// player and his teammate stood behind it, while west of its end the line is clear. Both ends are
// in the same rooms: the line is not held by a room or a portal (a player's roster room is
// another numbering).
#[test]
fn in_cl01s_library_the_bookcase_south_of_the_post_hides_who_stands_behind_it() {
    let Some((sim, _)) = library(OPEN) else { return };
    let (eye, from) = eye(&sim);
    let body = |feet: V3| [feet[0], feet[1] + 0.65 * sim.world.params().body_height(false), feet[2]];
    let head = |feet: V3| [feet[0], feet[1] + 0.94 * sim.world.params().body_height(false), feet[2]];
    for feet in BEHIND {
        let rooms = sim.line_rooms(feet, None);
        assert_eq!(rooms, from, "{feet:?} is in the post's rooms");
        assert!(!sim.sees_clear_in(eye, &from, body(feet), &rooms) && !sim.sees_clear_in(eye, &from, head(feet), &rooms), "{feet:?} is behind the bookcase");
    }
    let rooms = sim.line_rooms(OPEN, None);
    assert_eq!(rooms, from);
    assert!(sim.sees_clear_in(eye, &from, body(OPEN), &rooms));
}

// The owner's game: the terrorist took the player for its target and lost sight of him within
// 0.21 s (its target was gone from the next roster line, a second on), shorter than its pause
// before a first shot, so it never fired. Seen as long again in
// the open, it fires once the pause is over.
#[test]
fn a_terrorist_that_sees_a_player_for_less_than_its_reaction_pause_does_not_fire() {
    let Some((mut sim, slot)) = library(BEHIND[0]) else { return };
    let pause = {
        let m = sim.npcs[0].mind.as_ref().unwrap();
        original_ai::reaction_delay(original_ai::aim_skill(m.skill * 100.0, m.skill * 100.0, 1.0), m.alertness)
    };
    assert!(pause > 0.21, "an AK-47 terrorist's pause is {pause} s");
    // Behind the bookcase it does not see him
    assert_eq!(stand(&mut sim, slot, BEHIND[0], 0.5), 0);
    assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, None);
    // A moment in the open: it takes him for its target, and he is gone behind the bookcase again
    assert_eq!(stand(&mut sim, slot, OPEN, 0.2), 0);
    assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target, Some(slot), "it saw him");
    assert_eq!(stand(&mut sim, slot, BEHIND[0], 6.0), 0, "it fired at someone it no longer saw");

    // In the open for as long as its pause and more, it fires, not before the pause
    let Some((mut sim, slot)) = library(BEHIND[0]) else { return };
    stand(&mut sim, slot, BEHIND[0], 0.5);
    let start = sim.time;
    let still = crate::sim::Input::default();
    let mut first = None;
    while sim.time < start + 3.0 && first.is_none() {
        sim.players[slot].player.pos = OPEN;
        if sim.tick(&[still], crate::sim::TICK).iter().any(|e| matches!(e, crate::sim::Event::CharacterShot { .. })) {
            first = Some(sim.time - start);
        }
    }
    let first = first.expect("it fires at a player it sees");
    assert!(first > pause, "its first shot came {first} s after it saw him, within its {pause} s pause");
}
