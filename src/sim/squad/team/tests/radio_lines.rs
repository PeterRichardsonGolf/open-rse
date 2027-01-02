//! Two radio lines: the mission's first sight of a terrorist, and Hold Control
use super::super::*;
use super::*;

/// Who has said one of the lines `names`, in order
fn said(squad: &Squad, names: &[&str]) -> Vec<usize> {
    squad.said.iter().filter(|s| names.iter().any(|n| voice::kind_of(n).map(Line::Kind) == Some(s.line))).map(|s| s.speaker).collect()
}

fn contact(squad: &Squad) -> Vec<usize> {
    said(squad, &["cont", "sight"])
}

/// Turns every man of the teams to face `at`, and the player `player_at`
fn face(sim: &mut Sim, squad: &mut Squad, at: V3, player_at: V3) {
    let turns: Vec<(usize, f32)> = squad.members.iter_mut().chain(squad.others.iter_mut().flat_map(|t| &mut t.members)).map(|m| {
        let yaw = yaw_of(sub(at, sim.eye(m.slot)));
        m.gunner.face_now(yaw, 0.0);
        (m.slot, yaw)
    }).collect();
    for (slot, yaw) in turns {
        sim.players[slot].look.0 = crate::sim::quantize(yaw);
    }
    if !squad.members.iter().any(|m| m.slot == HUMAN) {
        let yaw = yaw_of(sub(player_at, sim.eye(HUMAN)));
        sim.players[HUMAN].look.0 = crate::sim::quantize(yaw);
    }
}

const FOE: V3 = [0.0, 0.0, 300.0];
const AWAY: V3 = [0.0, 0.0, -2000.0];

fn teams(ai: RainbowAi) -> (Sim, Squad) {
    let (mut sim, mut squad) = two_teams(1, 2, (-200.0, -200.0), &[]);
    sim.original_brain = true;
    sim.god = true;
    squad.set_ai(ai, 7);
    (sim, squad)
}

#[test]
fn the_first_to_see_a_terrorist_says_so_once_for_all_teams() {
    let (mut sim, mut squad) = teams(RainbowAi::Original);
    go(&mut sim, &mut squad, 0.1);
    sim.npcs.push(blind_terrorist_at(FOE));
    face(&mut sim, &mut squad, FOE, AWAY);
    go(&mut sim, &mut squad, 2.0);
    let who = contact(&squad);
    assert_eq!(who.len(), 1, "{:?}", squad.said);
    assert_ne!(who[0], HUMAN);
}

#[test]
fn when_the_player_sees_one_first_no_one_ever_says_it() {
    let (mut sim, mut squad) = teams(RainbowAi::Original);
    go(&mut sim, &mut squad, 0.1);
    sim.npcs.push(blind_terrorist_at(FOE));
    face(&mut sim, &mut squad, AWAY, FOE);
    go(&mut sim, &mut squad, TICK);
    face(&mut sim, &mut squad, FOE, FOE);
    go(&mut sim, &mut squad, 2.0);
    assert!(squad.members.iter().any(|m| !m.seen.is_empty()), "the men saw him too");
    assert!(contact(&squad).is_empty(), "{:?}", squad.said);
}

#[test]
fn a_terrorist_no_one_sees_uses_nothing_up() {
    let (mut sim, mut squad) = teams(RainbowAi::Original);
    go(&mut sim, &mut squad, 0.1);
    // A wall between him and everyone
    let open = std::mem::replace(&mut sim.world, crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-1500.0, 0.0, 195.0], [1500.0, 400.0, 205.0])]));
    sim.npcs.push(blind_terrorist_at(FOE));
    face(&mut sim, &mut squad, FOE, FOE);
    go(&mut sim, &mut squad, 0.3);
    assert!(contact(&squad).is_empty(), "{:?}", squad.said);
    sim.world = open;
    face(&mut sim, &mut squad, FOE, AWAY);
    go(&mut sim, &mut squad, 2.0);
    assert_eq!(contact(&squad).len(), 1, "{:?}", squad.said);
}

#[test]
fn a_watched_man_in_the_players_body_says_it_like_any_other() {
    let (mut sim, mut squad) = room(1);
    sim.original_brain = true;
    sim.god = true;
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 0.2);
    sim.npcs.push(blind_terrorist_at(FOE));
    for m in squad.others[0].members.iter_mut() {
        let to = if m.slot == HUMAN { FOE } else { AWAY };
        let yaw = yaw_of(sub(to, sim.eye(m.slot)));
        m.gunner.face_now(yaw, 0.0);
        sim.players[m.slot].look.0 = crate::sim::quantize(yaw);
    }
    go(&mut sim, &mut squad, TICK);
    go(&mut sim, &mut squad, TICK);
    assert_eq!(contact(&squad), [HUMAN], "{:?}", squad.said);
}

#[test]
fn hold_control_is_said_by_the_players_man_on_and_off() {
    let (mut sim, mut squad) = teams(RainbowAi::Original);
    go(&mut sim, &mut squad, 0.1);
    squad.said.clear();
    squad.command(&mut sim, HUMAN, Command::TeamHoldControl);
    squad.command(&mut sim, HUMAN, Command::TeamHoldControl);
    assert_eq!(said(&squad, &["alhld", "algo"]), [HUMAN, HUMAN]);
    let lines: Vec<Line> = squad.said.iter().map(|s| s.line).collect();
    assert_eq!(lines, ["alhld", "algo"].map(|n| Line::Kind(voice::kind_of(n).unwrap())));
}

#[test]
fn an_elite_teams_radio_is_as_it_was() {
    let (mut sim, mut squad) = teams(RainbowAi::Elite);
    go(&mut sim, &mut squad, 0.1);
    sim.npcs.push(blind_terrorist_at(FOE));
    face(&mut sim, &mut squad, FOE, AWAY);
    go(&mut sim, &mut squad, 1.0);
    assert!(contact(&squad).is_empty());
    squad.said.clear();
    squad.command(&mut sim, HUMAN, Command::TeamHoldControl);
    assert_eq!(squad.said.iter().map(|s| s.line).collect::<Vec<_>>(), [Line::Ack]);
}
