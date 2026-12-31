use super::*;
use crate::collision::CollisionWorld;

/// The tick each death below happens at
const T: u32 = 6000;
/// The terrorist's eye, 15 m off in front of the operative at the origin
const KILLER_EYE: V3 = [0.0, 165.0, -1500.0];

fn world(boxes: &[(V3, V3)]) -> CollisionWorld {
    CollisionWorld::floor_with_boxes(0.0, 5000.0, boxes)
}

fn chest(feet: V3) -> V3 {
    [feet[0], feet[1] + 110.0, feet[2]]
}

/// A terrorist's line, fired from `eye` at operative `at` whose chest is `to`, the bullet stopping there
fn line(eye: V3, at: usize, to: V3) -> Option<Box<Line>> {
    Some(Box::new(Line { eye, aimed_at: Some(Actor::Player(at)), chest: Some(to), knows: Some("seen"), sight: Some("clear"), sight_test: Some("ai"), end: Some(to), ..Line::default() }))
}

/// Operative 1 standing at `feet`, shot dead at `T` by terrorist 0 from `KILLER_EYE`
fn death(feet: V3) -> FightEvent {
    FightEvent::Death {
        tick: T, victim: 1, killer: Some(0), cause: DeathCause::Terrorist, feet, eye: [feet[0], feet[1] + 165.0, feet[2]], crouched: false, reloading: false,
        killer_feet: Some([KILLER_EYE[0], 0.0, KILLER_EYE[2]]), killer_room: None, pierced: Vec::new(), line: line(KILLER_EYE, 1, chest(feet)),
    }
}

fn with(death: FightEvent, change: impl FnOnce(&mut FightEvent)) -> FightEvent {
    let mut d = death;
    change(&mut d);
    d
}

fn log(events: Vec<FightEvent>) -> FightLog {
    let mut log = FightLog::new();
    log.events = events;
    log
}

/// Operative 1's team when it died at `T`: it and operative 2
fn team() -> FightEvent {
    FightEvent::Team { tick: T, victim: 1, slots: vec![1, 2] }
}

fn shot_at(tick: u32, at: usize, to: V3) -> FightEvent {
    FightEvent::Shot { tick, shooter: Actor::Npc(0), eye: KILLER_EYE, dir: [0.0, 0.0, 1.0], line: line(KILLER_EYE, at, to) }
}

#[test]
fn a_death_in_the_open_with_no_cover_near_is_not_avoidable() {
    let d = death([0.0; 3]);
    assert_eq!(classify(&d, &log(vec![d.clone()]), &world(&[])), None);
    assert!(!through_geometry(&d, &world(&[])));
}

#[test]
fn a_death_in_the_open_with_cover_two_steps_away_is_exposed_with_cover_near() {
    // A crate a metre and a half to the side, between the killer and the spot beside it
    let w = world(&[([100.0, 0.0, -60.0], [200.0, 250.0, -20.0])]);
    let d = death([0.0; 3]);
    // The killer had them in its line for two seconds: time enough to run the 1.6 m there
    let had = FightEvent::Los { tick: T - 120, by: Actor::Npc(0), of: Actor::Player(1), clear: true };
    assert_eq!(classify(&d, &log(vec![had.clone(), d.clone()]), &w), Some(Avoidable::ExposedWithCoverNear));
    let cover = cover_near(&d, &log(vec![had.clone(), d.clone()]), &w).expect("the cover");
    assert!((cover.distance - 160.0).abs() < 1.0 && (cover.exposed - 2.0).abs() < 0.05 && cover.needed < 0.5, "{cover:?}");
    // For a sixth of a second only, there was no time to get there
    let brief = FightEvent::Los { tick: T - 10, by: Actor::Npc(0), of: Actor::Player(1), clear: true };
    assert_eq!(classify(&d, &log(vec![brief, d.clone()]), &w), None);
    // Another terrorist off to the side, with a line to them just before, sees every spot the crate hides
    let other = FightEvent::Los { tick: T - 60, by: Actor::Npc(5), of: Actor::Player(1), clear: true };
    let eyes = FightEvent::Eyes { tick: T, victim: 1, eyes: vec![(0, KILLER_EYE), (5, [1500.0, 165.0, 0.0])] };
    assert_eq!(classify(&d, &log(vec![had, other, d.clone(), eyes]), &w), None);
}

/// A cover map over the demo room with `points` (feet, grid place) in place of its own, each
/// probed with a wall beside it, as the scan leaves them
fn cover_map_of(points: &[(V3, u32)]) -> crate::sim::tactical::cover::CoverMap {
    use crate::sim::nav::Grid;
    use crate::sim::tactical::{cover::{CoverMap, CoverPoint, Probes}, mesh::NavMesh, rooms::Rooms};
    let sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
    let grid = Grid::new(&sim.world, &sim.level, &sim.visibility, &[([0.0; 3], sim.world.floor_rooms([0.0; 3]))]);
    let mesh = NavMesh::build(&grid);
    let rooms = Rooms::build(&sim, &mesh);
    let mut map = CoverMap::candidates(&grid, &mesh, &rooms, None, &sim.world);
    map.points = points.iter().map(|&(at, place)| CoverPoint {
        at, place, poly: 0, probes: Some(Probes { high: 1, low: 1, roof: false }), doorway: None, score: 1.0,
    }).collect();
    map
}

// Review focus: without a cover map every class is as it was
#[test]
fn without_a_cover_map_the_classes_are_unchanged() {
    let w = world(&[([100.0, 0.0, -60.0], [200.0, 250.0, -20.0])]);
    let d = death([0.0; 3]);
    let had = FightEvent::Los { tick: T - 120, by: Actor::Npc(0), of: Actor::Player(1), clear: true };
    let l = log(vec![had, d.clone()]);
    assert_eq!(classify_with(&d, &l, &w, None), classify(&d, &l, &w));
    assert_eq!(classify_with(&d, &l, &w, None), Some(Avoidable::ExposedWithCoverNear));
    assert_eq!(classify_with(&d, &log(vec![d.clone()]), &world(&[]), None), None);
}

// ExposedWithCoverNear with a cover map needs a scanned point within EXPOSED_COVER_NEAR of walking
// that is hidden at a crouched eye from the killer's eye
#[test]
fn exposed_with_cover_near_needs_a_point_hidden_from_the_killer() {
    use crate::sim::tactical::cover::Probes;
    let w = world(&[([100.0, 0.0, -60.0], [200.0, 250.0, -20.0])]);
    let d = death([0.0; 3]);
    let had = FightEvent::Los { tick: T - 120, by: Actor::Npc(0), of: Actor::Player(1), clear: true };
    let l = log(vec![had, d.clone()]);
    // Behind the crate from the killer, and in its line out on the open floor
    let (hidden, seen) = ([160.0, 0.0, 0.0], [-160.0, 0.0, 0.0]);
    let judge = |points: &[(V3, u32)], walk: Vec<f32>| {
        let map = cover_map_of(points);
        let check = CoverCheck { map: &map, walk: &|_, _| walk.clone() };
        classify_with(&d, &l, &w, Some(&check))
    };
    assert_eq!(judge(&[(hidden, 0)], vec![250.0]), Some(Avoidable::ExposedWithCoverNear), "hidden, 250 of walking");
    let no = Some(Avoidable::ExposedNoCoverNear);
    assert_eq!(judge(&[(hidden, 0)], vec![350.0]), no, "hidden, 350 of walking");
    assert_eq!(judge(&[(seen, 0)], vec![100.0]), no, "near, but the killer sees it");
    assert_eq!(judge(&[(seen, 0), (hidden, 1)], vec![100.0, 350.0]), no);
    assert_eq!(judge(&[(seen, 0), (hidden, 1)], vec![100.0, 250.0]), Some(Avoidable::ExposedWithCoverNear));
    assert_eq!(judge(&[(hidden, 0)], vec![f32::INFINITY]), no, "no way to it");
    // A point open all round is no cover
    let mut map = cover_map_of(&[(hidden, 0)]);
    map.points[0].probes = Some(Probes { high: 0, low: 0, roof: false });
    let check = CoverCheck { map: &map, walk: &|_, _| vec![50.0] };
    assert_eq!(classify_with(&d, &l, &w, Some(&check)), no);
    // A point the scan has not reached is not known
    let mut map = cover_map_of(&[(hidden, 0)]);
    map.points[0].probes = None;
    let check = CoverCheck { map: &map, walk: &|_, _| vec![50.0] };
    assert_eq!(classify_with(&d, &l, &w, Some(&check)), no);
    // Not exposed at all (no line to them): no class, with or without the map
    let none = classify_with(&d, &log(vec![d.clone()]), &world(&[]), Some(&check));
    assert_eq!(none, None);
}

// The map point must hide from every terrorist with a line to them, as the scorer's own spot does,
// not from the killer alone: here a second terrorist sees the point behind the first crate that the
// killer cannot, though its view of the scorer's own spot (160 along x) is shut by a second crate
#[test]
fn the_map_point_hides_from_every_terrorist_with_a_line_to_the_victim() {
    let w = world(&[([100.0, 0.0, -60.0], [200.0, 250.0, -20.0]), ([220.0, 0.0, -40.0], [260.0, 250.0, 40.0])]);
    let d = death([0.0; 3]);
    let second = [1500.0, 165.0, 0.0];
    let events = vec![
        FightEvent::Los { tick: T - 120, by: Actor::Npc(0), of: Actor::Player(1), clear: true },
        FightEvent::Los { tick: T - 60, by: Actor::Npc(5), of: Actor::Player(1), clear: true },
        d.clone(),
        FightEvent::Eyes { tick: T, victim: 1, eyes: vec![(0, KILLER_EYE), (5, second)] },
    ];
    let l = log(events);
    assert_eq!(classify_with(&d, &l, &w, None), Some(Avoidable::ExposedWithCoverNear), "the scorer's own spot hides from both");
    let seen_by_second = [160.0, 0.0, 100.0];
    let hidden_from_both = [160.0, 0.0, 0.0];
    let judge = |points: &[(V3, u32)]| {
        let map = cover_map_of(points);
        let walk = vec![100.0; points.len()];
        classify_with(&d, &l, &w, Some(&CoverCheck { map: &map, walk: &|_, _| walk.clone() }))
    };
    assert_eq!(judge(&[(seen_by_second, 0)]), Some(Avoidable::ExposedNoCoverNear));
    assert_eq!(judge(&[(seen_by_second, 0), (hidden_from_both, 1)]), Some(Avoidable::ExposedWithCoverNear));
}

// Every death is in one class or none, and the classes and the unclassed sum to the deaths; the new
// class is counted, shown, and out of the avoidable total
#[test]
fn the_classes_and_the_unclassed_sum_to_the_deaths() {
    let mut p = run_of_two();
    p.deaths[1].avoidable = Some(Avoidable::ExposedNoCoverNear);
    let mut third = p.deaths[1].clone();
    third.avoidable = None;
    p.deaths.push(third);
    let mut sum = Sum::default();
    sum.add(&p);
    let side = &sum.squad;
    assert_eq!(side.deaths, 2, "the squad's two");
    assert_eq!(side.avoidable.values().sum::<usize>() + side.unclassed(), side.deaths);
    assert_eq!(side.avoidable.get(&Avoidable::ExposedNoCoverNear), Some(&1));
    assert_eq!(side.avoidable_total(), 0, "run_of_two's first death is the lead's; the squad's only avoidable one was reclassed");
    assert!(!Avoidable::ExposedNoCoverNear.is_avoidable() && Avoidable::ALL.iter().filter(|a| a.is_avoidable()).count() == 6);
    let json = side.json();
    assert!(json.contains("\"exposed_no_cover_near\":1"), "{json}");
    assert!(json.contains("\"unclassed_deaths\":1") && json.contains("\"avoidable_deaths\":0"), "{json}");
    // And in the report's headline text
    let text = summary(&[(Mission { label: "demo".into(), file: "demo.mdf".into() }, 1, p)]);
    assert!(text.contains("exposed_no_cover_near 1") && text.contains("unclassed 1"), "{text}");
}

// Review focus: seeds 2k and 2k+1 no longer start the game the same way
#[test]
fn neighbouring_seeds_do_not_share_the_games_dice() {
    for k in 1..=20u64 {
        assert_ne!(mix_seed(2 * k) | 1, mix_seed(2 * k + 1) | 1, "seeds {} and {}", 2 * k, 2 * k + 1);
    }
    assert_eq!(mix_seed(7), mix_seed(7));
}

// Review focus: the tactical maps change no fight: one mission, two seeds, the same log, deaths and
// outcome with and without them; only the verdicts' class and the timing may differ. Needs the data.
#[test]
fn the_tactical_maps_change_no_fight() {
    if !Path::new("data/mission").is_dir() {
        return;
    }
    let m = Mission { label: "bt02_asl".into(), file: "BT02_ASLMed.mdf".into() };
    for seed in [2u64, 3] {
        let off = play_with(mission_game(&m, seed).unwrap(), 40.0, false);
        let on = play_with(mission_game(&m, seed).unwrap(), 40.0, true);
        assert_eq!(off.log.to_jsonl(), on.log.to_jsonl(), "seed {seed}: the fight log");
        assert_eq!((off.outcome, off.terrorists_down, off.deaths.len(), off.operative_seconds), (on.outcome, on.terrorists_down, on.deaths.len(), on.operative_seconds), "seed {seed}");
        let deaths = |p: &Played| p.deaths.iter().map(|d| (d.death.clone(), d.period)).collect::<Vec<_>>();
        assert_eq!(deaths(&off), deaths(&on), "seed {seed}");
        // The maps only move exposed deaths from ExposedWithCoverNear to ExposedNoCoverNear
        for (a, b) in off.deaths.iter().zip(&on.deaths) {
            assert!(a.avoidable == b.avoidable || (a.avoidable == Some(Avoidable::ExposedWithCoverNear) && b.avoidable == Some(Avoidable::ExposedNoCoverNear)),
                "seed {seed}: {:?} became {:?}", a.avoidable, b.avoidable);
        }
        assert!(off.tactical_ms.is_empty() && !on.tactical_ms.is_empty(), "the upkeep is timed with the maps on only");
    }
}

// The fight is the same, the killer had them in sight two seconds; what differs is whether the
// victim was firing back at the killer
#[test]
fn an_exposed_death_says_whether_the_victim_was_firing_back() {
    let w = world(&[([100.0, 0.0, -60.0], [200.0, 250.0, -20.0])]);
    let d = death([0.0; 3]);
    let had = FightEvent::Los { tick: T - 120, by: Actor::Npc(0), of: Actor::Player(1), clear: true };
    let quiet = cover_near(&d, &log(vec![had.clone(), d.clone()]), &w).expect("the cover");
    assert!(!quiet.engaged);
    // A shot of theirs at the killer's eye, a moment before
    let eye = [0.0, 165.0, 0.0];
    let to = [KILLER_EYE[0] - eye[0], KILLER_EYE[1] - eye[1], KILLER_EYE[2] - eye[2]];
    let n = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    let back = FightEvent::Shot { tick: T - 30, shooter: Actor::Player(1), eye, dir: to.map(|c| c / n), line: None };
    let firing = cover_near(&d, &log(vec![had.clone(), back, d.clone()]), &w).expect("the cover");
    assert!(firing.engaged);
    // A shot the other way is not at the killer
    let away = FightEvent::Shot { tick: T - 30, shooter: Actor::Player(1), eye, dir: [0.0, 0.0, 1.0], line: None };
    assert!(!cover_near(&d, &log(vec![had, away, d.clone()]), &w).expect("the cover").engaged);
}

// A shut door's leaf between them: a round the game says went through it is no fault, any other
// round is (a shut leaf of solid metal stops it)
#[test]
fn a_round_through_a_shut_door_it_did_not_pierce_is_through_geometry() {
    let w = CollisionWorld::floor_with_door(0.0, 5000.0, &[], ([-500.0, 0.0, -700.0], [500.0, 300.0, -680.0]));
    let d = death([0.0; 3]);
    assert!(through_geometry(&d, &w), "not pierced: through the leaf");
    let pierced = with(d, |d| if let FightEvent::Death { pierced, .. } = d { *pierced = vec![0] });
    assert!(!through_geometry(&pierced, &w), "pierced: as the game had it");
}

#[test]
fn a_face_the_game_leaves_out_is_neither_wall_nor_cover_to_the_scorer() {
    // The wall between them is a room's that does not count around the players now
    let mut w = CollisionWorld::floor_with_room_boxes(0.0, 5000.0, &[([-500.0, 0.0, -700.0], [500.0, 300.0, -680.0], Some(5))]);
    let d = death([0.0; 3]);
    w.set_active_rooms(Some(&[1]));
    assert!(!through_geometry(&d, &w));
    assert!(death_trace(&d, &w).is_some_and(|t| t.chest_clear));
    // Counted, it is in the way
    w.set_active_rooms(Some(&[5]));
    assert!(through_geometry(&d, &w));
}

#[test]
fn a_death_in_a_gap_in_a_wall_is_in_a_doorway() {
    // A wall across the way with a metre's gap at the origin
    let w = world(&[([-600.0, 0.0, -10.0], [-50.0, 250.0, 10.0]), ([50.0, 0.0, -10.0], [600.0, 250.0, 10.0])]);
    let d = death([0.0; 3]);
    assert_eq!(classify(&d, &log(vec![d.clone()]), &w), Some(Avoidable::InDoorway));
    // Half a corridor's length along, walls on both sides all the way, it is no doorway
    let corridor = world(&[([-50.0, 0.0, -600.0], [-40.0, 250.0, 600.0]), ([40.0, 0.0, -600.0], [50.0, 250.0, 600.0])]);
    let d = death([0.0, 0.0, 300.0]);
    assert_eq!(classify(&d, &log(vec![d.clone()]), &corridor), None);
}

#[test]
fn a_death_while_reloading_with_an_enemy_in_view_is_reloading_under_fire() {
    let d = with(death([0.0; 3]), |d| if let FightEvent::Death { reloading, .. } = d { *reloading = true });
    let seen = FightEvent::Sighting { tick: T - 30, by: Actor::Player(1), of: Actor::Npc(4), sight: "seen" };
    assert_eq!(classify(&d, &log(vec![seen, d.clone()]), &world(&[])), Some(Avoidable::ReloadingUnderFire));
    // Reloading with no terrorist in their view, it is not
    let lost = FightEvent::Sighting { tick: T - 10, by: Actor::Player(1), of: Actor::Npc(4), sight: "lost" };
    let seen = FightEvent::Sighting { tick: T - 30, by: Actor::Player(1), of: Actor::Npc(4), sight: "seen" };
    assert_eq!(classify(&d, &log(vec![seen, lost, d.clone()]), &world(&[])), None);
}

#[test]
fn a_death_in_the_line_of_a_terrorist_firing_at_another_is_crossed_line_of_fire() {
    // The terrorist fires at operative 2, eight metres past operative 1, who steps into the line
    let d = death([10.0, 0.0, 0.0]);
    let at_two = shot_at(T - 30, 2, [0.0, 110.0, 800.0]);
    assert_eq!(classify(&d, &log(vec![at_two, d.clone()]), &world(&[])), Some(Avoidable::CrossedLineOfFire));
    // Fire at operative 2 off to the side is no line operative 1 crossed
    let aside = shot_at(T - 30, 2, [900.0, 110.0, 0.0]);
    assert_eq!(classify(&d, &log(vec![aside, d.clone()]), &world(&[])), None);
    // Operative 2 fell to that burst before operative 1 did: still a line operative 1 stepped into
    let two_down = with(death([0.0, 0.0, 800.0]), |d| if let FightEvent::Death { tick, victim, .. } = d { (*tick, *victim) = (T - 10, 2) });
    let at_two = shot_at(T - 30, 2, [0.0, 110.0, 800.0]);
    assert_eq!(classify(&d, &log(vec![at_two, two_down, d.clone()]), &world(&[])), Some(Avoidable::CrossedLineOfFire));
}

#[test]
fn a_death_from_a_room_no_one_had_entered_by_an_unseen_terrorist_is_an_ambush() {
    let d = with(death([0.0; 3]), |d| if let FightEvent::Death { killer_room, .. } = d { *killer_room = Some(7) });
    let events = vec![FightEvent::Room { tick: 10, who: 1, room: Some(3) }, shot_at(T - 20, 1, chest([0.0; 3])), d.clone(), team()];
    assert_eq!(classify(&d, &log(events), &world(&[])), Some(Avoidable::AmbushedFromUnclearedRoom));
    // Seen by an operative of its team before it opened fire, it ambushed no one
    let events = vec![FightEvent::Sighting { tick: T - 100, by: Actor::Player(2), of: Actor::Npc(0), sight: "seen" }, shot_at(T - 20, 1, chest([0.0; 3])), d.clone(), team()];
    assert_eq!(classify(&d, &log(events), &world(&[])), None);
}

// Whether anyone could have seen the killer is the bare line, whatever way they faced and however
// far the team looks: an operative with one to it before it opened fire was not ambushed
#[test]
fn an_ambush_is_judged_by_the_bare_line_not_by_how_the_team_looks() {
    let d = with(death([0.0; 3]), |d| if let FightEvent::Death { killer_room, .. } = d { *killer_room = Some(7) });
    let open = FightEvent::Open { tick: T - 100, operative: 2, terrorist: 0, clear: true };
    let events = vec![FightEvent::Room { tick: 10, who: 1, room: Some(3) }, open, shot_at(T - 20, 1, chest([0.0; 3])), d.clone(), team()];
    assert_eq!(classify(&d, &log(events), &world(&[])), None);
    // A line of the team's own view alone, with no bare line, is not it (the classifier does not
    // read the view)
    let los = FightEvent::Los { tick: T - 100, by: Actor::Player(2), of: Actor::Npc(0), clear: true };
    let events = vec![FightEvent::Room { tick: 10, who: 1, room: Some(3) }, los, shot_at(T - 20, 1, chest([0.0; 3])), d.clone(), team()];
    assert_eq!(classify(&d, &log(events), &world(&[])), Some(Avoidable::AmbushedFromUnclearedRoom));
}

// Only the victim's own team's lines count, and only in the half minute before the killer first
// fired at it; with no record of the team the class is not measured
#[test]
fn an_ambush_counts_only_the_victims_team_in_the_half_minute_before_the_killer_fired() {
    let d = with(death([0.0; 3]), |d| if let FightEvent::Death { killer_room, .. } = d { *killer_room = Some(7) });
    let room = FightEvent::Room { tick: 10, who: 1, room: Some(3) };
    let fired = shot_at(T - 20, 1, chest([0.0; 3]));
    // Operative 5, of another team, had a line to it just before
    let other_team = FightEvent::Open { tick: T - 100, operative: 5, terrorist: 0, clear: true };
    let events = vec![room.clone(), other_team, fired.clone(), d.clone(), team()];
    assert_eq!(ambushed(&d, &log(events.clone())), Some(true));
    assert_eq!(classify(&d, &log(events), &world(&[])), Some(Avoidable::AmbushedFromUnclearedRoom));
    // Operative 2, of its team, had one a minute before it fired, lost long before it did
    let long_ago = vec![
        room.clone(),
        FightEvent::Open { tick: T - 20 - 3600, operative: 2, terrorist: 0, clear: true },
        FightEvent::Open { tick: T - 20 - 3500, operative: 2, terrorist: 0, clear: false },
        fired.clone(),
        d.clone(),
        team(),
    ];
    assert_eq!(ambushed(&d, &log(long_ago)), Some(true));
    // Within the half minute, it counts
    let lately = vec![room.clone(), FightEvent::Open { tick: T - 600, operative: 2, terrorist: 0, clear: true }, fired.clone(), d.clone(), team()];
    assert_eq!(ambushed(&d, &log(lately)), Some(false));
    // No record of the team: not measured
    assert_eq!(ambushed(&d, &log(vec![room, fired, d.clone()])), None);
}

#[test]
fn a_death_from_an_enemy_in_a_cleared_room_is_not_an_ambush() {
    let d = with(death([0.0; 3]), |d| if let FightEvent::Death { killer_room, .. } = d { *killer_room = Some(7) });
    let events = vec![FightEvent::Room { tick: 10, who: 1, room: Some(3) }, FightEvent::Room { tick: 100, who: 2, room: Some(7) }, shot_at(T - 20, 1, chest([0.0; 3])), d.clone(), team()];
    assert_eq!(classify(&d, &log(events), &world(&[])), None);
}

#[test]
fn a_death_by_a_teammate_is_friendly_fire() {
    let d = with(death([0.0; 3]), |d| if let FightEvent::Death { killer, cause, .. } = d { (*killer, *cause) = (Some(2), DeathCause::FriendlyFire) });
    assert_eq!(classify(&d, &log(vec![d.clone()]), &world(&[])), Some(Avoidable::FriendlyFire));
}

#[test]
fn a_kill_through_a_wall_is_through_geometry_and_not_counted_avoidable() {
    // A wall between them, the bullet's path going through it to the chest; the operative was
    // reloading with the terrorist in view, which would count were the line not through the wall
    let w = world(&[([-500.0, 0.0, -700.0], [500.0, 300.0, -680.0])]);
    let d = with(death([0.0; 3]), |d| if let FightEvent::Death { reloading, .. } = d { *reloading = true });
    let seen = FightEvent::Sighting { tick: T - 30, by: Actor::Player(1), of: Actor::Npc(0), sight: "seen" };
    assert!(through_geometry(&d, &w));
    assert_eq!(classify(&d, &log(vec![seen, d.clone()]), &w), None);
    let trace = death_trace(&d, &w).expect("a bullet's death has a trace");
    assert!(!trace.chest_clear && trace.path_blocked_at.is_some_and(|b| (b - 800.0).abs() < 30.0), "{trace:?}");
}

#[test]
fn who_saw_whom_first_is_told_by_the_ai_and_by_the_line_of_sight_and_their_disagreement_flagged() {
    let d = death([0.0; 3]);
    let (op, ter) = (Actor::Player(1), Actor::Npc(0));
    let events = vec![
        FightEvent::Los { tick: T - 300, by: op, of: ter, clear: true },
        FightEvent::Los { tick: T - 300, by: ter, of: op, clear: true },
        // The terrorist's AI had them before any line was clear: through the wall, say
        FightEvent::Sighting { tick: T - 600, by: ter, of: op, sight: "seen" },
        FightEvent::Sighting { tick: T - 200, by: op, of: ter, sight: "seen" },
        // A glimpse is no sight: told apart
        FightEvent::Sighting { tick: T - 900, by: ter, of: op, sight: "glimpsed" },
        FightEvent::Sighting { tick: T - 800, by: ter, of: op, sight: "out of view" },
        d.clone(),
    ];
    let mut l = log(events);
    l.events.sort_by_key(|e| e.tick());
    let f = first_sight(&d, &l, 4);
    assert_eq!((f.ai_operative, f.ai_terrorist, f.los_operative, f.los_terrorist), (Some(T - 200), Some(T - 600), Some(T - 300), Some(T - 300)));
    assert_eq!(f.ai_terrorist_glimpse, Some(T - 900));
    assert_eq!((f.ai_first(), f.los_first()), (Some("terrorist"), Some("tie")));
    assert!(f.disagreement.as_deref().is_some_and(|w| w.contains("terrorist's AI saw") && !w.contains("operative's")), "{f:?}");
    // Within the slower side's look round, two firsts are a tie, and no disagreement
    assert_eq!(first_of(Some(100), Some(97), 4), Some("tie"));
    assert_eq!(first_of(Some(100), Some(90), 4), Some("terrorist"));
    let events = vec![
        FightEvent::Los { tick: T - 300, by: op, of: ter, clear: true },
        FightEvent::Los { tick: T - 300, by: ter, of: op, clear: true },
        FightEvent::Sighting { tick: T - 303, by: ter, of: op, sight: "seen" },
        FightEvent::Sighting { tick: T - 300, by: op, of: ter, sight: "seen" },
        d.clone(),
    ];
    let mut l = log(events);
    l.events.sort_by_key(|e| e.tick());
    let f = first_sight(&d, &l, 4);
    assert_eq!((f.ai_first(), f.los_first(), f.disagreement.as_deref()), (Some("tie"), Some("tie"), None));
}

#[test]
fn the_rate_interval_is_the_poissons() {
    // 10 events in an hour: the exact interval is 4.80 to 18.39
    let (low, high) = rate_interval(10, 1.0);
    assert!((low - 4.80).abs() < 0.05 && (high - 18.39).abs() < 0.1, "{low} {high}");
    let (low, high) = rate_interval(0, 2.0);
    assert!(low == 0.0 && (high - 1.84).abs() < 0.05, "{low} {high}");
}

#[test]
fn the_mission_list_reads_a_label_and_a_file_a_line() {
    let m = parse_missions("# comment\nBT02 BT02_ASLMed.mdf  # assault\n\nrm05 RM05Med.mdf\n").unwrap();
    assert_eq!(m, [Mission { label: "BT02".into(), file: "BT02_ASLMed.mdf".into() }, Mission { label: "rm05".into(), file: "RM05Med.mdf".into() }]);
    assert!(parse_missions("BT02\n").is_err());
}

/// The demo room with a terrorist standing ready at one end, and the lead and one teammate at the
/// other; a second terrorist, bored and short-sighted, faces them from the middle, near enough to
/// glimpse them both but not to see them
fn demo_game(seed: u64) -> Game {
    use crate::collision::Params;
    use crate::mission::{Alertness, Stance};
    let level = std::rc::Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed, culling: true };
    let npc = crate::sim::characters::Npc {
        pos: [0.0, 0.0, 300.0], floor: 0.0, yaw: 180.0, stance: Some(Stance::Stand),
        mind: Some(crate::sim::terrorist::Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3)),
        ..Default::default()
    };
    let far = crate::sim::characters::Npc {
        pos: [60.0, 0.0, 0.0], floor: 0.0, yaw: 180.0, stance: Some(Stance::Stand),
        mind: Some(crate::sim::terrorist::Mind::new(Alertness::Bored, 0.4, 0.3, 420.0, crate::sim::aim::MP5K, 30, 3)),
        ..Default::default()
    };
    let mut sim = Sim::new(level, world, config, None, vec![npc, far]);
    let slot = sim.add_player([0.0, 0.0, -350.0]).unwrap();
    let mut squad = crate::sim::squad::Squad::new(None);
    squad.enlist_at(&mut sim, slot, &[[120.0, 0.0, -350.0]], 1);
    Game { sim, squad, lead: crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), seed), nav: None, slot, view: TeamView::original(), rules: None }
}

// A teammate whose own view had a clear line to its killer that its AI never saw along is
// flagged, as the terrorist's side is; the lead's AI is not logged, so its answer is unknown and
// its side is not judged
#[test]
fn a_teammate_that_never_saw_along_a_clear_line_is_flagged_and_the_leads_ai_is_unknown() {
    let d = death([0.0; 3]);
    let (op, ter) = (Actor::Player(1), Actor::Npc(0));
    let events = vec![
        FightEvent::Los { tick: T - 300, by: op, of: ter, clear: true },
        FightEvent::Los { tick: T - 300, by: ter, of: op, clear: true },
        FightEvent::Sighting { tick: T - 300, by: ter, of: op, sight: "seen" },
        d.clone(),
    ];
    let l = log(events);
    let f = first_sight(&d, &l, 4);
    assert!(f.disagreement.as_deref().is_some_and(|w| w.contains("the operative had a clear line")), "{f:?}");
    let lead = first_sight(&d, &l, 0);
    assert_eq!(lead.ai_first(), Some("unknown"));
    assert_eq!(lead.disagreement, None, "{lead:?}");
}

// A friendly-fire death has no who-saw-whom-first: its AI answer is none, not the bot lead's unknown
#[test]
fn a_death_by_a_teammate_has_no_ai_answer_rather_than_unknown() {
    let d = with(death([0.0; 3]), |d| if let FightEvent::Death { killer, cause, .. } = d { (*killer, *cause) = (Some(2), DeathCause::FriendlyFire) });
    for period in [0, 4] {
        assert_eq!(first_sight(&d, &log(vec![d.clone()]), period).ai_first(), None, "period {period}");
    }
}

/// A run with one death driven by the bot lead and one by the squad, each avoidable
fn run_of_two() -> Played {
    let judged = |victim: usize, period: u32, avoidable: Avoidable, engaged: bool| Judged {
        death: with(death([0.0; 3]), |d| if let FightEvent::Death { victim: v, .. } = d { *v = victim }),
        period,
        ambush_measured: true,
        avoidable: Some(avoidable),
        through_geometry: false,
        trace: None,
        cover: Some(Cover { spot: [0.0; 3], distance: 160.0, exposed: 2.0, needed: 0.3, engaged }),
        first: FirstSight::default(),
        telemetry: Telemetry::default(),
    };
    Played {
        log: FightLog::new(),
        outcome: "lost",
        failure: None,
        seconds: 60.0,
        deaths: vec![judged(0, 0, Avoidable::ExposedWithCoverNear, false), judged(1, 4, Avoidable::ExposedWithCoverNear, false)],
        terrorists: 1,
        terrorists_down: 0,
        operative_seconds: 120.0,
        squad_fight_seconds: 3600.0,
        lead_fight_seconds: 1800.0,
        tick_ms: Vec::new(),
        squad_ai_ms: Vec::new(),
        tactical_ms: Vec::new(),
        stuck: Vec::new(),
        stuck_clusters: Vec::new(),
        people: [0; 2],
    }
}

// A hunt is scored as a game played alone starts it: the game's count of random terrorists on
// the level's walking graph, the same for the same seed, and its rules on. Needs the game's data.
#[test]
fn a_hunt_is_scored_with_its_random_terrorists_started() {
    if !Path::new("data/mission").is_dir() {
        return;
    }
    let m = Mission { label: "bt02_tht".into(), file: "BT02_THT.tht".into() };
    let (a, b) = (mission_game(&m, 4).unwrap(), mission_game(&m, 4).unwrap());
    let armed = |g: &Game| g.sim.npcs.iter().filter(|n| n.mind.is_some()).map(|n| n.pos).collect::<Vec<_>>();
    assert_eq!(armed(&a).len(), crate::mission::HUNT_TERRORISTS);
    assert_eq!(armed(&a), armed(&b), "the same seed starts them in the same places");
    // Neighbouring seeds too
    let (two, three) = (mission_game(&m, 2).unwrap(), mission_game(&m, 3).unwrap());
    assert_ne!(armed(&two), armed(&three), "seeds 2 and 3 start them in places of their own");
    assert_ne!(armed(&a), armed(&mission_game(&m, 5).unwrap()), "and 4 and 5");
    assert!(a.sim.rules.is_some(), "the hunt's rules are on");
}

/// What the tests' reports say they were made with
fn made() -> Made<'static> {
    Made { ai: Ai::Original, build: "abc1234", jobs: 2, determinism: "checked", player_senses: false }
}

// A class no death could be judged for is null in the report, not a word where a count goes:
// the judged-count field beside it says why
#[test]
fn an_ambush_no_death_could_be_judged_for_is_null_in_the_report() {
    let mut run = run_of_two();
    for d in &mut run.deaths {
        d.ambush_measured = false;
    }
    let json = report(&[(Mission { label: "two".into(), file: "two.mdf".into() }, 1, run)], 60.0, 1, &made());
    assert!(json.contains("\"ambushed_from_uncleared_room\":null"), "{json}");
    assert!(json.contains("\"ambush_measured_deaths\":0"), "{json}");
    assert!(!json.contains("not measured"), "{json}");
    // Judged for one death: a count, even of none
    let json = report(&[(Mission { label: "two".into(), file: "two.mdf".into() }, 1, run_of_two())], 60.0, 1, &made());
    assert!(json.contains("\"ambushed_from_uncleared_room\":0"), "{json}");
}

// The report says which code made it and under which rules, and which of its figures are wall
// clock: the whole tick's time and the squad's own thinking, each apart
#[test]
fn the_report_records_its_build_rules_and_wall_clock_figures() {
    let mut run = run_of_two();
    run.tick_ms = vec![1.0, 2.0, 3.0];
    run.squad_ai_ms = vec![0.25, 0.5, 0.75];
    let json = report(&[(Mission { label: "two".into(), file: "two.mdf".into() }, 1, run)], 60.0, 1, &made());
    assert!(json.contains("\"build\":\"abc1234\""), "{json}");
    assert!(json.contains("\"ai\":\"original\""), "{json}");
    let rules = rules();
    assert!(!rules.modern_handling && !rules.corpse_settle && !rules.corpse_clear && rules.death_fall_speed == 1.0, "the original's rules");
    assert!(json.contains("\"rules\":{\"difficulty\":\"medium\""), "{json}");
    for field in ["\"modern_handling\":false", "\"death_fall_speed\":1.00", "\"corpse_settle\":false", "\"corpse_clear\":false", "\"respawn\":false", "\"god\":false"] {
        assert!(json.contains(field), "{field} in {json}");
    }
    assert!(json.contains("\"tick_ms\":{\"mean\":2.000,\"p95\":3.000,\"max\":3.000}"), "{json}");
    assert!(json.contains("\"squad_ai_ms_per_tick\":{\"mean\":0.500,\"p95\":0.750,\"max\":0.750}"), "{json}");
    assert!(json.contains("\"wall_clock\":{\"fields\":[\"tick_ms\",\"squad_ai_ms_per_tick\",\"tactical_ms\"],\"jobs\":2"), "{json}");
    assert!(!json.contains("\"ai_ms_per_tick\""), "the old key, which timed the whole tick, is gone: {json}");
}

// The whole tick and the squad's thinking are timed apart: one figure each a tick, the squad's
// within the tick's. A squad no one asked to time itself does not.
#[test]
fn the_squads_thinking_is_timed_apart_from_the_tick() {
    let p = play(demo_game(3), 2.0);
    assert!(!p.tick_ms.is_empty());
    assert_eq!(p.squad_ai_ms.len(), p.tick_ms.len());
    assert!(p.squad_ai_ms.iter().zip(&p.tick_ms).all(|(ai, tick)| ai <= tick), "{:?} {:?}", p.squad_ai_ms, p.tick_ms);
    assert!(p.squad_ai_ms.iter().any(|&ms| ms > 0.0));
    let mut g = demo_game(3);
    let input = g.lead.think(&g.sim, None, g.slot, &crate::net::client::Frame::default(), crate::net::round::RoundState::default());
    g.squad.tick(&mut g.sim, g.slot, input);
    assert_eq!(g.squad.thinking(), None);
}

// The squad's rate counts only the deaths and the fight time of the operatives the squad's AI
// drove; the bot lead's are beside it
#[test]
fn only_the_squads_deaths_and_time_count_toward_the_squad_rate() {
    let runs = vec![(Mission { label: "two".into(), file: "two.mdf".into() }, 1, run_of_two())];
    let by = sums(&runs);
    let s = &by[0].1;
    assert_eq!((s.squad.deaths, s.lead.deaths), (1, 1));
    assert_eq!(s.squad.rate(0).0, 1.0, "one death in an hour of the squad's");
    assert_eq!(s.lead.rate(0).0, 2.0, "one in half an hour of the bot's");
    assert_eq!((s.squad.rate(1).0, s.squad.rate(2).0), (0.0, 1.0), "besides exposed none; exposed, not engaged one");
    assert_eq!(headline(&by, false, 0).0, 1.0);
}

// Review focus: attaching the fight log (and the scorer's watch) changes nothing in the game:
// the checksum is the same every tick with it on and off, the terrorists' and the squad's paths both
#[test]
fn attaching_the_log_leaves_the_game_as_it_was_every_tick() {
    let run = |on: bool| -> (Vec<u64>, Option<FightLog>) {
        let mut g = demo_game(3);
        if on {
            g.sim.fight_log = Some(FightLog::new());
        }
        let operatives: Vec<usize> = (0..g.sim.players.len()).filter(|&s| g.sim.players[s].active).collect();
        let terrorists: Vec<usize> = (0..g.sim.npcs.len()).collect();
        let mut sums = Vec::new();
        for _ in 0..(8.0 / TICK) as usize {
            let input = g.lead.think(&g.sim, None, g.slot, &crate::net::client::Frame::default(), crate::net::round::RoundState::default());
            g.squad.tick(&mut g.sim, g.slot, input);
            if on {
                watch(&mut g.sim, &g.squad, &g.view, &operatives, &terrorists);
            }
            sums.push(g.sim.checksum());
        }
        (sums, g.sim.fight_log.take())
    };
    let ((off, none), (on, log)) = (run(false), run(true));
    assert!(none.is_none());
    let log = log.unwrap();
    let has = |f: fn(&FightEvent) -> bool| log.events.iter().any(f);
    // The far terrorist glimpses both of them: the second only as the record tests every player
    assert!(has(|e| matches!(e, FightEvent::Sighting { by: Actor::Npc(1), of: Actor::Player(0), sight: "glimpsed", .. })), "the lead glimpsed");
    assert!(has(|e| matches!(e, FightEvent::Sighting { by: Actor::Npc(1), of: Actor::Player(1), sight: "glimpsed", .. })), "the teammate glimpsed");
    assert!(has(|e| matches!(e, FightEvent::Shot { shooter: Actor::Npc(_), .. })), "the terrorist fired");
    assert!(has(|e| matches!(e, FightEvent::Sighting { by: Actor::Npc(_), .. })), "the terrorist's sight was logged");
    assert!(has(|e| matches!(e, FightEvent::Sighting { by: Actor::Player(_), .. })), "the teammate's sight was logged");
    assert_eq!(off.len(), on.len());
    let first = off.iter().zip(&on).position(|(a, b)| a != b);
    assert_eq!(first, None, "the game went another way at tick {first:?}");
}

// Review focus: the scorer gives the same log, byte for byte, for the same seed
#[test]
fn the_scorer_is_deterministic() {
    let (a, b) = (play(demo_game(3), 8.0), play(demo_game(3), 8.0));
    let kinds = |p: &Played, f: fn(&FightEvent) -> bool| p.log.events.iter().filter(|e| f(e)).count();
    assert!(kinds(&a, |e| matches!(e, FightEvent::Shot { .. })) > 0, "shots were fired: {}", a.log.to_jsonl());
    assert!(kinds(&a, |e| matches!(e, FightEvent::Sighting { .. })) > 0, "sightings were noted");
    assert!(kinds(&a, |e| matches!(e, FightEvent::Los { .. })) > 0, "the scorer's lines were noted");
    assert_eq!(a.log.to_jsonl(), b.log.to_jsonl());
    let verdicts = |p: &Played| p.deaths.iter().map(|d| death_json("demo", 3, d)).collect::<Vec<_>>();
    assert_eq!(verdicts(&a), verdicts(&b));
    assert_eq!((a.outcome, a.terrorists_down, a.operative_seconds), (b.outcome, b.terrorists_down, b.operative_seconds));
    // The whole report is the same too, but for its wall-clock figures
    let untimed = |p: &Played| {
        let mut p = p.clone();
        p.tick_ms.clear();
        p.squad_ai_ms.clear();
        p.tactical_ms.clear();
        report(&[(Mission { label: "demo".into(), file: "demo.mdf".into() }, 3, p)], 8.0, 1, &made())
    };
    assert_eq!(untimed(&a), untimed(&b));
}

/// Why a teammate with a clear line in its own view to the terrorist that killed it had no sight
/// of it from its AI: plays a mission (`SCORE_MISSION`, default BT02_ASLMed.mdf; `SCORE_SEED`,
/// default 1; `SECS`, default 300) and, for up to `CASES` (default 3) such deaths, prints the
/// member's own state at each of its scans from the line's first clear tick to its death: what it
/// was doing, what its scan found, the way it faced and its target. Needs the game's data.
#[test]
#[ignore = "manual: prints a teammate's scans around a death the scorer flags"]
fn member_blind_spots() {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
    let m = Mission { label: "diag".into(), file: env("SCORE_MISSION", "BT02_ASLMed.mdf").into() };
    let seed: u64 = env("SCORE_SEED", "1").parse().unwrap();
    let secs: f32 = env("SECS", "300").parse().unwrap();
    let cases: usize = env("CASES", "3").parse().unwrap();
    let mut g = match mission_game(&m, seed) {
        Ok(g) => g,
        Err(e) => {
            println!("skipped: {e}");
            return;
        }
    };
    g.sim.fight_log = Some(FightLog::new());
    let operatives: Vec<usize> = (0..g.sim.players.len()).filter(|&s| g.sim.players[s].active).collect();
    let terrorists: Vec<usize> = (0..g.sim.npcs.len()).filter(|&i| g.sim.npcs[i].mind.is_some()).collect();
    // Each member's state at every tick: (tick, slot, doing, seen, facing, all round, target)
    let mut rows: Vec<(u32, usize, String, Vec<usize>, f32, bool, Option<usize>)> = Vec::new();
    let mut periods: BTreeMap<usize, u32> = BTreeMap::new();
    let mut slot = g.slot;
    for _ in 0..(secs / TICK) as usize {
        let input = g.lead.think(&g.sim, g.nav.as_ref(), slot, &crate::net::client::Frame::default(), crate::net::round::RoundState::default());
        g.squad.tick(&mut g.sim, slot, input);
        let tick = g.sim.tick_number();
        for t in g.squad.teams() {
            for mm in t.members() {
                let (facing, all_round) = mm.view(g.sim.time);
                rows.push((tick, mm.slot, format!("{:?}", mm.doing), mm.seen().to_vec(), facing, all_round, mm.target()));
            }
        }
        let members: BTreeSet<usize> = g.squad.teams().flat_map(|t| t.members().iter().map(|m| m.slot)).collect();
        let log = g.sim.fight_log.as_ref().unwrap();
        for e in log.events.iter().rev().take_while(|e| e.tick() + 1 >= tick) {
            if let FightEvent::Death { victim, .. } = e {
                periods.entry(*victim).or_insert(if members.contains(victim) { g.view.scan_every } else { 0 });
            }
        }
        if let Some(next) = g.squad.hand_over(&mut g.sim, slot) {
            slot = next;
        }
        watch(&mut g.sim, &g.squad, &g.view, &operatives, &terrorists);
        if g.sim.rules.as_ref().is_some_and(|r| r.ended.is_some()) || operatives.iter().all(|&s| !alive(&g.sim, s)) {
            break;
        }
    }
    let log = g.sim.fight_log.take().unwrap();
    let mut shown = 0;
    for d in log.events.iter().filter(|e| matches!(e, FightEvent::Death { .. })) {
        let FightEvent::Death { tick, victim, killer: Some(k), feet, .. } = d else { continue };
        let f = first_sight(d, &log, periods.get(victim).copied().unwrap_or(0));
        println!("DEATH p{victim} by n{k} tick {tick} period {} ai {:?} los {:?} flag {:?}", f.operative_period, f.ai_operative, f.los_operative, f.disagreement);
        // A flagged teammate, or (with `LEADS` set) one who led when they died, whose sight is not logged
        let flagged = f.disagreement.as_deref().is_some_and(|w| w.contains("the operative had a clear line"));
        let lead = std::env::var("LEADS").is_ok() && f.operative_period == 0 && f.ai_operative.is_none() && f.los_operative.is_some();
        if !(flagged || lead) || shown >= cases {
            continue;
        }
        if f.operative_period == 0 {
            println!("  p{victim} led the team when it died: a bot whose sight is not logged");
        }
        shown += 1;
        let from = f.los_operative.unwrap_or(*tick);
        let killer = &g.sim.npcs[*k];
        println!("CASE p{victim} killed by n{k} at tick {tick}; feet {feet:?}; killer at {:?}; first sight {f:?}", killer.pos);
        for e in log.events.iter().filter(|e| (from.saturating_sub(10)..=*tick).contains(&e.tick())) {
            let mine = match e {
                FightEvent::Los { by, of, .. } | FightEvent::Sighting { by, of, .. } => (*by == Actor::Player(*victim) && *of == Actor::Npc(*k)) || (*by == Actor::Npc(*k) && *of == Actor::Player(*victim)),
                FightEvent::Shot { shooter, .. } => *shooter == Actor::Npc(*k) || *shooter == Actor::Player(*victim),
                FightEvent::Order { .. } | FightEvent::Death { .. } => true,
                _ => false,
            };
            if mine {
                println!("  EVENT {}", e.to_json());
            }
        }
        for r in rows.iter().filter(|r| r.1 == *victim && (from..=*tick).contains(&r.0) && r.0 % 4 == 0) {
            println!("  MEMBER tick {} doing {} seen {:?} facing {:.0} all_round {} target {:?}", r.0, r.2, r.3, r.4, r.5, r.6);
        }
    }
    println!("cases shown: {shown}");
}

// The pass bar: elite must cut the squad's avoidable rate to half of the original's or less, with its
// interval's upper end under the original's rate, lose no more missions and bring down no fewer terrorists
fn bar(rate: f32, ci_hi: f32, lost: usize, down: usize) -> BarInputs {
    BarInputs { avoidable_rate: rate, ci_hi, lost, terrorists_down: down }
}

#[test]
fn the_bar_passes_at_half_with_a_clear_interval() {
    let v = pass_bar(&bar(26.5, 30.0, 3, 40), &bar(13.0, 18.0, 3, 40));
    assert!(v.pass, "{:?}", v.lines);
    assert!(v.lines.iter().any(|l| l.contains("13.0") && l.contains("26.5")), "each line has its numbers: {:?}", v.lines);
    assert!(v.lines.iter().any(|l| l.contains("rrlab --elite-perf")), "the budget line points at the perf run: {:?}", v.lines);
}

#[test]
fn the_bar_fails_above_half() {
    assert!(!pass_bar(&bar(26.5, 30.0, 3, 40), &bar(13.3, 18.0, 3, 40)).pass);
}

#[test]
fn the_bar_fails_when_the_interval_reaches_the_original() {
    assert!(!pass_bar(&bar(26.5, 30.0, 3, 40), &bar(13.0, 26.6, 3, 40)).pass);
}

#[test]
fn the_bar_fails_with_one_more_mission_lost() {
    assert!(!pass_bar(&bar(26.5, 30.0, 3, 40), &bar(13.0, 18.0, 4, 40)).pass);
}

#[test]
fn the_bar_fails_with_fewer_terrorists_down() {
    assert!(!pass_bar(&bar(26.5, 30.0, 3, 40), &bar(13.0, 18.0, 3, 39)).pass);
}

#[test]
fn elite_off_names_parse_and_a_bad_one_is_refused() {
    let s = elite_switches("watch, cover", true).unwrap();
    assert!(!s.watch && !s.cover && s.sight && s.player_senses);
    assert!(!elite_switches("", false).unwrap().player_senses, "the run's flag, whatever the list");
    assert!(elite_switches("cover,flying", false).is_err());
}

#[test]
fn player_senses_flag_is_recorded_in_the_rules_json() {
    assert!(rules_json(&rules(), true).contains("\"player_senses\":true"));
    assert!(rules_json(&rules(), false).contains("\"player_senses\":false"));
}

// An elite game is the elite team: the same seed twice gives the same log, and the stats come from the plan's actors
#[test]
fn an_elite_mission_game_is_elite_and_deterministic() {
    if !Path::new("data/mission").is_dir() {
        return;
    }
    let m = Mission { label: "bt02_asl".into(), file: "BT02_ASLMed.mdf".into() };
    let g = mission_game_with(&m, 1, Ai::Elite, elite_switches("", false).unwrap()).unwrap();
    assert_eq!(g.squad.elite_view().is_some(), true);
    assert!(g.sim.free_doors);
    assert!(!g.squad.switches.player_senses);
    assert_eq!(g.view, TeamView::elite(&g.sim));
    let a = play_with(g, 20.0, true);
    let b = play_with(mission_game_with(&m, 1, Ai::Elite, elite_switches("", false).unwrap()).unwrap(), 20.0, true);
    assert_eq!(a.log.to_jsonl(), b.log.to_jsonl());
}

#[test]
fn a_scored_game_has_the_original_brain_as_asked() {
    if !Path::new("data/mission").is_dir() {
        return;
    }
    let m = Mission { label: "bt02_asl".into(), file: "BT02_ASLMed.mdf".into() };
    assert!(mission_game(&m, 2).unwrap().sim.original_brain);
    assert!(mission_game_brain(&m, 2, Ai::Original, Switches::default(), true).unwrap().sim.original_brain);
    assert!(!mission_game_brain(&m, 2, Ai::Original, Switches::default(), false).unwrap().sim.original_brain);
}

#[test]
fn the_original_mission_game_is_as_before() {
    if !Path::new("data/mission").is_dir() {
        return;
    }
    let m = Mission { label: "bt02_asl".into(), file: "BT02_ASLMed.mdf".into() };
    let g = mission_game_with(&m, 2, Ai::Original, Switches::default()).unwrap();
    assert!(g.squad.elite_view().is_none() && !g.sim.free_doors);
    assert_eq!(g.view, TeamView::original());
    let a = play_with(g, 20.0, false);
    let b = play_with(mission_game(&m, 2).unwrap(), 20.0, false);
    assert_eq!(a.log.to_jsonl(), b.log.to_jsonl());
}

fn stuck_at(at: V3, put_back: bool) -> Stuck {
    Stuck { t: 1.0, slot: 1, at, secs: 5.0, put_back }
}

// Stuck events within the radius flat and the band high are one place; a far or another floor's
// begins its own; the biggest comes first, with its mean place, its put-backs and its room
#[test]
fn stuck_events_are_gathered_by_place_and_floor() {
    let events = [
        stuck_at([0.0, 0.0, 0.0], false),
        stuck_at([100.0, 10.0, 0.0], true),
        stuck_at([0.0, 0.0, 100.0], true),
        stuck_at([5000.0, 0.0, 0.0], false),
        stuck_at([0.0, 400.0, 0.0], false),
    ];
    let c = stuck_clusters(&events, |p| (p[0] < 1000.0).then_some(70));
    assert_eq!(c.len(), 3);
    assert_eq!((c[0].count, c[0].put_back, c[0].room), (3, 2, Some(70)));
    assert!((c[0].centre[0] - 100.0 / 3.0).abs() < 1e-3 && (c[0].centre[2] - 100.0 / 3.0).abs() < 1e-3);
    assert_eq!(c.iter().filter(|c| c.count == 1).count(), 2);
    assert!(c.iter().any(|c| c.centre[0] == 5000.0 && c.room.is_none()));
    assert!(stuck_clusters(&[], |_| None).is_empty());
}

/// A mission with the game's data, and the squad's grid on its level reaching `from`
fn squad_grid_of(file: &str, map: &str, from: [f32; 3]) -> Option<(Game, crate::net::tactics::Navigation)> {
    let m = Mission { label: "grid".into(), file: file.into() };
    let g = mission_game_with(&m, 1, Ai::Elite, elite_switches("", false).unwrap()).ok()?;
    let nav = crate::net::tactics::Navigation::for_squad_from(&g.sim, map, &[from]);
    Some((g, nav))
}

#[test]
fn on_rm15_no_way_off_room_507s_lip_crosses_a_stretch_with_no_floor() {
    let lip = [27408.0f32, 30067.0, 25848.0];
    let Some((g, nav)) = squad_grid_of("RM15_ASLMed.mdf", "data/map/rm15/rm15.map", lip) else { return };
    let sim = &g.sim;
    let mut legs = 0;
    for (i, at, _) in nav.grid.points() {
        if ((at[0] - lip[0]).powi(2) + (at[2] - lip[2]).powi(2)).sqrt() > 80.0 || (at[1] - lip[1]).abs() > 20.0 { continue }
        for (j, _, door) in nav.grid.links_of(i) {
            if door.is_some() { continue }
            let to = nav.grid.points().nth(j as usize).map(|p| p.1).unwrap();
            legs += 1;
            for k in 1..4 {
                let f = k as f32 / 4.0;
                let (x, z) = (at[0] + (to[0] - at[0]) * f, at[2] + (to[2] - at[2]) * f);
                let ground = sim.world.ground_at(x, z, at[1].max(to[1]) + 175.0);
                assert!(ground.is_some(), "the way {at:?} -> {to:?} crosses no floor at ({x}, {z})");
            }
        }
    }
    assert!(legs > 0, "no place on the lip");
}

#[test]
fn on_rm15_the_way_off_room_507s_lip_keeps_to_floor_on_every_leg() {
    let from = [27408.0f32, 30067.0, 25848.0];
    let Some((g, nav)) = squad_grid_of("RM15_ASLMed.mdf", "data/map/rm15/rm15.map", from) else { return };
    let sim = &g.sim;
    // Team 1's Go point, 446 below
    let to = [26944.5f32, 29621.625, 26070.1];
    let way = nav.grid.path_past_doors(&sim.world, from, &sim.standing_rooms(from, None).0, to, &sim.standing_rooms(to, None).0, &[], &[]).expect("a way");
    let mut at = from;
    for &(next, _) in &way {
        let n = ((next[0] - at[0]).hypot(next[2] - at[2]) / 5.0).ceil().max(1.0) as usize;
        for k in 1..n {
            let f = k as f32 / n as f32;
            let (x, z) = (at[0] + (next[0] - at[0]) * f, at[2] + (next[2] - at[2]) * f);
            assert!(sim.world.ground_at(x, z, at[1].max(next[1]) + 175.0).is_some(), "the leg {at:?} -> {next:?} crosses no floor at ({x}, {z})");
        }
        at = next;
    }
}

#[test]
fn on_rm15_team_ones_leader_walks_off_room_507s_lip_by_another_way() {
    let m = Mission { label: "lip".into(), file: "RM15_ASLMed.mdf".into() };
    let Ok(mut g) = mission_game_with(&m, 1, Ai::Elite, elite_switches("", false).unwrap()) else { return };
    let slot = g.slot;
    // Team 1's leader starts on the lip and has a Go point 446 below it
    let lip = [27408.0f32, 30067.0, 25848.0];
    // (before he would be put back as stuck)
    for _ in 0..((9.0 / TICK) as usize) {
        let input = g.lead.think(&g.sim, g.nav.as_ref(), slot, &crate::net::client::Frame::default(), crate::net::round::RoundState::default());
        g.squad.tick(&mut g.sim, slot, input);
    }
    let now = g.sim.players[3].player.pos;
    assert!((now[0] - lip[0]).hypot(now[2] - lip[2]) > 30.0, "the leader stands at the lip: {now:?}");
}

#[test]
fn on_rm02_a_team_starting_where_two_rooms_overlap_has_a_way_on_through_its_room() {
    // Team 1's start, where room 605 lies over room 100 with no doorway between them, and its Go point
    let (from, to) = ([38904.0, 32767.0, 32702.0], [37846.0, 32767.0, 32965.7]);
    let Some((g, nav)) = squad_grid_of("RM02_hrcMed.mdf", "data/map/rm02/rm02.map", from) else { return };
    let sim = &g.sim;
    let way = nav.grid.path_past_doors(&sim.world, from, &sim.standing_rooms(from, None).0, to, &sim.standing_rooms(to, None).0, &[], &[]);
    assert!(way.is_ok(), "{way:?}");
}

#[test]
fn on_rm02_a_member_standing_under_the_stair_has_a_way_up_it() {
    // Where team 3's second man stops at the foot of the stair (its underside over his head),
    // and his leader at the top
    let (from, to) = ([39993.86, 32767.0, 31957.0], [40357.63, 32967.0, 31733.604]);
    let Some((g, nav)) = squad_grid_of("RM02_hrcMed.mdf", "data/map/rm02/rm02.map", from) else { return };
    let sim = &g.sim;
    let way = nav.grid.path_past_doors(&sim.world, from, &sim.standing_rooms(from, None).0, to, &sim.standing_rooms(to, None).0, &[], &[]);
    assert!(way.is_ok(), "{way:?}");
}

/// Each operative's slot with the kit and gear his plan gives him, read straight from the plan: the
/// player at his place, his team's members in the order of the plan's other places then the
/// fill-ins, then each other team's members
fn planned_kits<'a>(start: &'a crate::plan::Start, game: &Game) -> Vec<(usize, &'a [(String, u32)], &'a [(String, u32)])> {
    let mut out = vec![(game.slot, start.kits[start.place].as_slice(), start.gear[start.place].as_slice())];
    let kits = start.kits.iter().enumerate().filter(|(k, _)| *k != start.place).map(|(_, k)| k).chain(&start.other_kits);
    let gear = start.gear.iter().enumerate().filter(|(k, _)| *k != start.place).map(|(_, g)| g).chain(&start.other_gear);
    out.extend(game.squad.members().iter().map(|m| m.slot).zip(kits.zip(gear)).map(|(s, (k, g))| (s, k.as_slice(), g.as_slice())));
    for team in game.squad.teams().skip(1) {
        let plan = start.teams.iter().find(|p| p.number == team.team.number).expect("the team's plan");
        out.extend(team.members().iter().zip(&plan.members).map(|(m, op)| (m.slot, op.kit.as_slice(), op.gear.as_slice())));
    }
    out
}

// A plan with one team is that team's plan: its men run it in watch mode as the teams of a larger plan run theirs.
// Needs the game's data.
#[test]
fn a_plan_of_one_team_is_run_too() {
    // (CL11's man waits for Alpha where he starts, the others walk at once)
    for (name, walks) in [("cl11", false), ("rm06", true), ("rm11", true)] {
        let Some(file) = crate::mission::find(Path::new(name), crate::mission::Difficulty::Medium) else {
            eprintln!("SKIPPED: no mission file for {name}");
            continue;
        };
        let start = crate::mission::insertion_of(&file, crate::plan::StartRule::live(mix_seed(1))).expect("the mission has a plan");
        assert!(!start.several_teams(), "{name} has one team");
        let steps = start.teams[0].orders.len();
        let m = Mission { label: name.into(), file };
        let mut game = live_mission_game(&m, 1, Ai::Original, elite_switches("", false).unwrap(), crate::mission::Difficulty::Medium).unwrap();
        let slot = game.slot;
        game.squad.observe(&mut game.sim, slot);
        let from = game.sim.players[slot].player.pos;
        for _ in 0..(8.0 / crate::sim::TICK) as usize {
            game.squad.tick(&mut game.sim, slot, crate::sim::Input::default());
        }
        let at = game.sim.players[slot].player.pos;
        let team = game.squad.teams().find(|t| t.team.number == start.team).expect("the player's team");
        assert!(steps > 1 && team.team.current().is_some(), "{name}: {steps} steps, he is on {:?}", team.team.current());
        assert_eq!((at[0] - from[0]).hypot(at[2] - from[2]) > 100.0, walks, "{name}: he is at {at:?}");
    }
}

// `rrlab campaign` plays the game a game played alone deals: every operative carries the kit,
// grenades and armour his plan gives him, read from the game's files, not the built-in gun.
// Needs the game's data.
#[test]
fn a_live_game_arms_each_operative_with_his_plans_kit() {
    if !Path::new("data/kit").is_dir() || !Path::new("data/mission").is_dir() {
        eprintln!("SKIPPED: no game data in data/kit and data/mission");
        return;
    }
    let dir = Path::new("data/kit");
    for name in ["tm01", "cl01"] {
        let file = crate::mission::find(Path::new(name), crate::mission::Difficulty::Medium).expect("the mission's file");
        let m = Mission { label: name.into(), file: file.clone() };
        for ai in [Ai::Original, Ai::Elite] {
            let game = live_mission_game(&m, 1, ai, elite_switches("", false).unwrap(), crate::mission::Difficulty::Medium).unwrap();
            let start = crate::mission::insertion_of(&file, crate::plan::StartRule::live(mix_seed(1))).expect("the mission has a plan");
            let planned = planned_kits(&start, &game);
            assert!(planned.len() > 1, "{name}: a team is dealt: {planned:?}");
            let carried = carried(&game.sim, &game.squad, game.slot);
            for (slot, kit, gear) in planned {
                let p = &game.sim.players[slot];
                let guns: Vec<String> = crate::weapon::read_kit(dir, kit).iter().map(|(w, _)| w.file.clone()).collect();
                assert!(!guns.is_empty(), "{name}: the plan's kit {kit:?} reads");
                assert_eq!(p.arms.held.iter().map(|h| h.weapon.file.clone()).collect::<Vec<_>>(), guns, "{name} {ai:?}: operative {slot}'s guns");
                let grenades: Vec<(String, u32)> = crate::equipment::read_grenades(dir, gear).iter().map(|(d, n)| (d.name.clone(), *n)).collect();
                assert_eq!(p.gear.items.iter().map(|i| (i.def.name.clone(), i.full)).collect::<Vec<_>>(), grenades, "{name} {ai:?}: operative {slot}'s grenades");
                let armour = crate::equipment::read_armor(dir, gear).unwrap_or_default();
                assert_eq!(p.armor, armour, "{name} {ai:?}: operative {slot}'s armour");
                // And the run's record says so
                let said = carried.iter().find(|c| c.slot == slot).unwrap_or_else(|| panic!("{name}: operative {slot} in the record"));
                assert_eq!((&said.guns, &said.grenades, said.armour), (&guns, &grenades, armour));
            }
        }
    }
}
