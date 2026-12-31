use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::shell::tables::parse_colours;
use crate::sim::squad::Squad;
use crate::sim::{Config, Sim};
use crate::waypoint::Waypoint;

/// A colour table of our own, each key a colour no other has, to tell which key a draw took
fn tables() -> Tables {
    let keys = [
        "RSC_MAP_PROXIMITY_MINE", "RSC_MAP_BACKGROUND", "RSC_MAP_BORDER", "RSC_MAP_SHADOW", "RSC_MAP_WALL", "RSC_MAP_OBJECT_WALL",
        "RSC_MAP_ACTOR", "RSC_MAP_ACTORDOWN", "RSC_MAP_ALLY", "RSC_MAP_ALLYDOWN", "RSC_MAP_NEUTRAL", "RSC_MAP_NEUTRALDOWN",
        "RSC_MAP_ENEMY", "RSC_MAP_ENEMYDOWN", "RSC_MAP_PLAN", "RSC_MAP_DOOR", "RSC_MAP_WINDOW", "RSC_MAP_INSERTIONZONE",
        "RSC_MAP_EXTRACTIONZONE", "RSC_MAP_TEAM_BLUE", "RSC_MAP_TEAM_RED", "RSC_MAP_TEAM_GREEN", "RSC_MAP_TEAM_GOLD",
        "RSC_MAP_TEAMDOWN_BLUE", "RSC_MAP_TEAMDOWN_RED", "RSC_MAP_TEAMDOWN_GREEN", "RSC_MAP_TEAMDOWN_GOLD", "RSC_MAP_MISSIONOBJECTIVE",
    ];
    let text: String = keys.iter().enumerate().map(|(i, k)| format!("{k} {} 1 2\n", i + 10)).collect();
    Tables { colours: parse_colours(&text), ..Tables::default() }
}

fn key(t: &Tables, k: &str) -> Rgb {
    t.colours[k]
}

const RECT: [f32; 4] = [3.0, 4.0, 155.0, 113.0];
const FULL: [f32; 4] = [0.0, 0.0, 1920.0, 1080.0];

fn view() -> MapView {
    MapView { centre: [0.0, 0.0], zoom: DEFAULT_ZOOM, turn: 0.0, levels: vec![1.0], team: 0, selected: true, pixel: 1.0 }
}

fn colours_of(draws: &[Draw]) -> Vec<Rgb> {
    draws.iter().filter_map(|d| match d {
        Draw::Line { colour, .. } | Draw::Fill { colour, .. } | Draw::Circle { colour, .. } | Draw::Outline { colour, .. } => Some(*colour),
        _ => None,
    }).collect()
}

fn count(draws: &[Draw], c: Rgb, what: fn(&Draw) -> bool) -> usize {
    draws.iter().filter(|d| what(d) && colours_of(std::slice::from_ref(d)) == vec![c]).count()
}

fn is_line(d: &Draw) -> bool {
    matches!(d, Draw::Line { .. })
}

fn is_circle(d: &Draw) -> bool {
    matches!(d, Draw::Circle { .. })
}

fn is_fill(d: &Draw) -> bool {
    matches!(d, Draw::Fill { .. })
}

fn sim() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -350.0]).unwrap();
    sim
}

fn terrorist(at: [f32; 3], terrorist: bool) -> crate::sim::characters::Npc {
    crate::sim::characters::Npc { pos: at, floor: at[1], terrorist, ..Default::default() }
}

#[test]
fn zoom_steps_and_limits_are_the_originals() {
    assert_eq!([0, 1, 2, 3, 4].map(MapView::start_zoom), [2.5, 5.0, 10.0, 20.0, 40.0], "world units a pixel, closest first");
    assert_eq!(MapView::start_zoom(NORMAL_ZOOM), DEFAULT_ZOOM);
    assert_eq!(MapView::start_zoom(9), DEFAULT_ZOOM, "a choice that cannot be is the default");
    let mut v = MapView::new(10.0);
    v.zoom_in();
    assert_eq!(v.zoom, 7.5);
    v.zoom_out();
    assert_eq!(v.zoom, 11.25);
    // No limit either way
    for _ in 0..40 {
        v.zoom_in();
    }
    assert!(v.zoom < 0.01 && v.zoom > 0.0);
    for _ in 0..80 {
        v.zoom_out();
    }
    assert!(v.zoom > 1.0e6);
}

#[test]
fn an_operator_is_a_circle_and_a_facing_line_in_its_team_colour() {
    let t = tables();
    let me = Mark::Operator { at: [0.0, 0.0], facing: [0.0, 1.0], team: 2, down: false, label: None };
    let green = key(&t, "RSC_MAP_TEAM_GREEN");
    // On the full screen the ring is big: a radius of 36.25 world units at 10 * 155 / 1920 a pixel
    let d = map_draws(&view(), FULL, &[], &[me.clone()], &t);
    let ring = d.iter().find_map(|d| match d { Draw::Circle { centre, radius, colour } if *colour == green => Some((*centre, *radius)), _ => None });
    assert_eq!(ring, Some(([960.0, 539.0], 44.0)));
    assert_eq!(count(&d, green, is_fill), 2, "the five-pixel plus");
    let facing = d.iter().find_map(|d| match d { Draw::Line { a, b, colour } if *colour == green => Some((*a, *b)), _ => None }).unwrap();
    assert_eq!(facing.0, [960.0, 539.0]);
    assert!((facing.1[0] - 960.0).abs() <= 1.0 && (facing.1[1] - (539.0 - 44.0)).abs() <= 1.0, "straight up, a body's radius long: {facing:?}");
    // On the small map the ring is 3 pixels: drawn
    let small = map_draws(&view(), RECT, &[], &[me.clone()], &t);
    assert!(small.iter().any(|d| matches!(d, Draw::Circle { radius, .. } if *radius == 3.0)));
    // Zoomed out, it is under 3 pixels: no ring, the plus and line still there
    let mut far = view();
    far.zoom_out();
    let small = map_draws(&far, RECT, &[], &[me], &t);
    assert_eq!(count(&small, green, is_circle), 0);
    assert_eq!(count(&small, green, is_fill), 2);
}

#[test]
fn a_fallen_operator_takes_the_down_colour() {
    let t = tables();
    let down = Mark::Operator { at: [0.0, 0.0], facing: [0.0, 1.0], team: 0, down: true, label: None };
    let d = map_draws(&view(), RECT, &[], &[down], &t);
    let c = key(&t, "RSC_MAP_TEAMDOWN_BLUE");
    assert_eq!((count(&d, c, is_fill), count(&d, c, is_circle), count(&d, c, is_line)), (2, 1, 1));
    // Characters likewise
    for (kind, fallen, k) in [(Kind::Enemy, true, "RSC_MAP_ENEMYDOWN"), (Kind::Enemy, false, "RSC_MAP_ENEMY"), (Kind::Neutral, true, "RSC_MAP_NEUTRALDOWN"), (Kind::Neutral, false, "RSC_MAP_NEUTRAL")] {
        let d = map_draws(&view(), RECT, &[], &[Mark::Character { at: [50.0, 0.0], facing: [1.0, 0.0], kind, down: fallen, label: None }], &t);
        assert_eq!(count(&d, key(&t, k), is_fill), 2, "{k}");
    }
}

#[test]
fn the_route_is_drawn_in_the_team_colour_through_every_waypoint() {
    let t = tables();
    let route = Mark::Route { team: 1, points: vec![[0.0, 0.0], [0.0, 200.0], [150.0, 200.0], [150.0, 400.0]] };
    let d = map_draws(&view(), RECT, &[], &[route], &t);
    let red = key(&t, "RSC_MAP_TEAM_RED");
    assert_eq!(count(&d, red, is_line), 3, "from the watched man through each point");
    let squares: Vec<&Draw> = d.iter().filter(|d| matches!(d, Draw::Fill { rect, colour } if *colour == red && rect[2] == 3.0 && rect[3] == 3.0)).collect();
    assert_eq!(squares.len(), 3, "a square at each point, none where he stands");
    assert_eq!(count(&d, key(&t, "RSC_MAP_PLAN"), is_line), 0, "not the plan's own colour key");
}

#[test]
fn a_plan_with_no_route_draws_none() {
    let mut sim = sim();
    let squad = Squad::new(None);
    sim.players[0].look.0 = crate::sim::quantize(0.0);
    let m = marks(&sim, 0, Some(&squad), &[], &[], false);
    assert!(!m.iter().any(|m| matches!(m, Mark::Route { .. })), "{m:?}");
    // With points, the route starts where the player stands
    let route = [Waypoint { at: [100.0, 0.0, 0.0], action: None, step: 0 }, Waypoint { at: [100.0, 0.0, 200.0], action: None, step: 1 }];
    let m = marks(&sim, 0, Some(&squad), &route, &[], false);
    assert!(m.contains(&Mark::Route { team: 0, points: vec![[0.0, -350.0], [100.0, 0.0], [100.0, 200.0]] }), "{m:?}");
}

#[test]
fn characters_show_only_when_known() {
    let mut sim = sim();
    sim.npcs = vec![terrorist([100.0, 0.0, 100.0], true), terrorist([-100.0, 0.0, 100.0], false), terrorist([0.0, 0.0, 300.0], true)];
    let chars = |m: &[Mark]| m.iter().filter(|m| matches!(m, Mark::Character { .. })).cloned().collect::<Vec<_>>();
    assert!(chars(&marks(&sim, 0, None, &[], &[], false)).is_empty(), "no one known, no one marked");
    let m = chars(&marks(&sim, 0, None, &[], &[(0, false), (1, true)], false));
    assert_eq!(m.len(), 2);
    assert!(matches!(m[0], Mark::Character { at: [100.0, 100.0], kind: Kind::Enemy, down: false, .. }), "{m:?}");
    assert!(matches!(m[1], Mark::Character { kind: Kind::Neutral, .. }), "a hostage is neutral: {m:?}");
    // On hard, a terrorist only sensed or glimpsed is neutral, one in full sight is not
    let m = chars(&marks(&sim, 0, None, &[], &[(0, false)], true));
    assert!(matches!(m[0], Mark::Character { kind: Kind::Neutral, .. }), "{m:?}");
    let m = chars(&marks(&sim, 0, None, &[], &[(0, true)], true));
    assert!(matches!(m[0], Mark::Character { kind: Kind::Enemy, .. }), "{m:?}");
}

#[test]
fn the_watched_man_and_every_teams_operators_are_marked_in_their_colours() {
    let mut sim = sim();
    let mut squad = Squad::new(None);
    let mine = squad.enlist(&mut sim, 0, &[[50.0, 0.0, -350.0]], 1);
    let mut other = Squad::new(None);
    other.team.number = 3;
    let theirs = other.raise_team(&mut sim, &[[200.0, 0.0, 0.0]], 0.0);
    squad.add_team(other);
    let m = marks(&sim, 0, Some(&squad), &[], &[], false);
    let ops: Vec<(f32, u32)> = m.iter().filter_map(|m| match m { Mark::Operator { at, team, .. } => Some((at[0], *team)), _ => None }).collect();
    assert_eq!(ops[0], (0.0, 0), "the watched man first");
    assert!(ops.contains(&(sim.players[mine[0]].player.pos[0], 0)), "{ops:?}");
    assert!(ops.contains(&(sim.players[theirs[0]].player.pos[0], 3)), "{ops:?}");
    assert_eq!(ops.len(), 3);
    assert!(m.iter().all(|m| !matches!(m, Mark::Operator { label: Some(_), .. })), "no names written");
}

#[test]
fn only_the_floors_the_watched_man_is_on_are_marked() {
    let mut map = crate::demo::map();
    // A second floor over the room, its own planning level
    let mut upper = map.rooms.rooms[0].clone();
    upper.section_name = "2".into();
    upper.sherman_levels[0].tm_with_aabb[0].aabb = [-500.0, 400.0, -500.0, 500.0, 700.0, 500.0];
    upper.sherman_levels[0].floors = vec![2.0];
    map.rooms.rooms.push(upper);
    map.planning_levels.levels.push(crate::map::PlanningLevel { level_number: 2.0, floor_height: 400.0, room_names: vec!["2".into()] });
    assert_eq!(levels_at(&map, [0.0, 0.0, 0.0]), vec![1.0]);
    assert_eq!(levels_at(&map, [0.0, 400.0, 0.0]), vec![2.0]);
    let level = Rc::new(map);
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -350.0]).unwrap();
    sim.npcs = vec![terrorist([100.0, 0.0, 100.0], true), terrorist([100.0, 400.0, 100.0], true)];
    let route = [Waypoint { at: [0.0, 400.0, 0.0], action: None, step: 0 }];
    let m = marks(&sim, 0, None, &route, &[(0, false), (1, false)], false);
    let chars: Vec<&Mark> = m.iter().filter(|m| matches!(m, Mark::Character { .. })).collect();
    assert_eq!(chars.len(), 1, "the one upstairs is not shown: {m:?}");
    assert!(!m.iter().any(|m| matches!(m, Mark::Route { .. })), "nor the route's point upstairs");
    let mut v = view();
    v.follow([0.0, 400.0, 0.0], [0.0, 1.0], &sim.level);
    assert_eq!(v.levels, vec![2.0]);
    assert!(v.shows(&[2.0]) && !v.shows(&[1.0]));
}

#[test]
fn mines_show_only_with_the_sensor_in_hand() {
    use crate::equipment::{ChargeKind, parse_item};
    let mut sim = sim();
    let hb = Rc::new(parse_item("ST_EQP_HBSENSOR\n\"HeartbeatSensor\"\nSpecial\n20\n\"a.rsb\"\n\"b.rsb\"\n\"original cross\"\n").unwrap());
    sim.give_items(0, &[(hb, 1)]);
    sim.gadgets.placed.push(crate::gadget::Placed { kind: ChargeKind::Proximity, pos: [100.0, 0.0, 0.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, by: 1, record: String::new(), model: None, leaf: None, id: 0, set_at: 0.0 });
    let mines = |sim: &Sim| marks(sim, 0, None, &[], &[], false).into_iter().filter(|m| matches!(m, Mark::Mine { .. })).count();
    assert_eq!(mines(&sim), 0, "the sensor carried, not in hand");
    sim.gadgets.loadout(0).selected = Some(0);
    assert_eq!(mines(&sim), 1);
    let remote = Rc::new(parse_item("ST_EQP_REMOTE_HBS\n\"RemoteHeartbeatSensor\"\n\"DropItem\"\n10\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"none\"\n\"remhbsensor.sob\"\n").unwrap());
    sim.give_items(0, &[(remote, 1)]);
    assert_eq!(mines(&sim), 0, "the remote sensor carried, not in hand");
    sim.gadgets.loadout(0).selected = Some(0);
    assert_eq!(mines(&sim), 1, "the remote sensor in hand shows them too");
    let t = tables();
    let d = map_draws(&view(), RECT, &[], &[Mark::Mine { at: [100.0, 0.0] }], &t);
    let c = key(&t, "RSC_MAP_PROXIMITY_MINE");
    assert_eq!((count(&d, c, is_fill), count(&d, c, is_line), count(&d, c, is_circle)), (2, 1, 0));
}

#[test]
fn a_decoy_is_marked_as_a_man_of_its_side_while_a_sensor_finds_it() {
    use crate::equipment::DropKind;
    use crate::gadget::Puck;
    let mut sim = sim();
    let decoy = Puck { kind: DropKind::Decoy, ..Puck::sensor([100.0, 0.0, 0.0], 0) };
    sim.gadgets.pucks.push(decoy);
    let decoys = |sim: &Sim| marks(sim, 0, None, &[], &[], false).into_iter().filter(|m| matches!(m, Mark::Character { .. })).collect::<Vec<_>>();
    assert!(decoys(&sim).is_empty(), "no sensor is out");
    sim.gadgets.pucks.push(Puck::sensor([200.0, 0.0, 0.0], 0));
    assert_eq!(decoys(&sim), [Mark::Character { at: [100.0, 0.0], facing: [0.0, 1.0], kind: Kind::Ally, down: false, label: None }]);
    let t = tables();
    let d = map_draws(&view(), RECT, &[], &decoys(&sim), &t);
    assert!(count(&d, key(&t, "RSC_MAP_ALLY"), is_fill) > 0);
}

#[test]
fn everything_is_clipped_to_the_window_rect() {
    let t = tables();
    let wires = [Wire { level: 1.0, walls: vec![[[-5000.0, 0.0], [5000.0, 30.0]]], ..Wire::default() }];
    let marks = [
        Mark::Route { team: 0, points: vec![[0.0, 0.0], [0.0, 5000.0], [-9000.0, -9000.0]] },
        Mark::Operator { at: [2000.0, 0.0], facing: [1.0, 0.0], team: 0, down: false, label: None },
        Mark::Character { at: [745.0, 0.0], facing: [1.0, 0.0], kind: Kind::Enemy, down: false, label: None },
        Mark::Zone { kind: ZoneKind::Extraction, rect: [[-3000.0, -3000.0], [3000.0, 3000.0]] },
    ];
    let d = map_draws(&view(), RECT, &wires, &marks, &t);
    assert_eq!(d.first(), Some(&Draw::Clip(Some(RECT))));
    assert_eq!(d.last(), Some(&Draw::Clip(None)));
    let inside = |p: [f32; 2]| p[0] >= RECT[0] && p[1] >= RECT[1] && p[0] <= RECT[0] + RECT[2] - 1.0 && p[1] <= RECT[1] + RECT[3] - 1.0;
    for x in &d {
        match x {
            Draw::Line { a, b, .. } => assert!(inside(*a) && inside(*b), "{x:?}"),
            Draw::Fill { rect, .. } | Draw::Outline { rect, .. } => assert!(inside([rect[0], rect[1]]) && inside([rect[0] + rect[2] - 1.0, rect[1] + rect[3] - 1.0]), "{x:?}"),
            Draw::Circle { centre, radius, .. } => assert!(inside([centre[0] - radius, centre[1] - radius]) && inside([centre[0] + radius, centre[1] + radius]), "{x:?}"),
            _ => {}
        }
    }
    // The character at the window's edge keeps its plus and line, not its ring
    assert_eq!(count(&d, key(&t, "RSC_MAP_ENEMY"), is_circle), 0);
}

#[test]
fn doors_windows_and_object_walls_are_not_drawn() {
    let t = tables();
    let wires = [Wire { level: 1.0, walls: Vec::new(), object_walls: vec![[[0.0, 0.0], [10.0, 0.0]]], doors: vec![[[0.0, 0.0], [10.0, 0.0]]], windows: vec![[[0.0, 0.0], [10.0, 0.0]]], ..Wire::default() }];
    let d = map_draws(&view(), RECT, &wires, &[], &t);
    for k in ["RSC_MAP_DOOR", "RSC_MAP_WINDOW", "RSC_MAP_OBJECT_WALL", "RSC_MAP_ACTOR", "RSC_MAP_ACTORDOWN", "RSC_MAP_ALLY", "RSC_MAP_BORDER"] {
        assert!(!colours_of(&d).contains(&key(&t, k)), "{k}");
    }
}

#[test]
fn the_shown_levels_walls_draw_in_the_wall_colour() {
    let t = tables();
    let wires = [
        Wire { level: 1.0, walls: vec![[[0.0, 0.0], [100.0, 0.0]], [[0.0, 10.0], [0.0, 90.0]]], ..Wire::default() },
        Wire { level: 2.0, walls: vec![[[0.0, 0.0], [100.0, 0.0]]], ..Wire::default() },
    ];
    let d = map_draws(&view(), RECT, &wires, &[], &t);
    assert_eq!(count(&d, key(&t, "RSC_MAP_WALL"), is_line), 2, "level 1's two lines, not level 2's");
    // Made from the geometry, they are drawn too, as the game draws those it makes
    let rebuilt = [Wire { rebuilt: true, ..wires[0].clone() }];
    assert_eq!(count(&map_draws(&view(), RECT, &rebuilt, &[], &t), key(&t, "RSC_MAP_WALL"), is_line), 2);
}

#[test]
fn zones_draw_in_their_keys_colours() {
    let t = tables();
    for (kind, k) in [(ZoneKind::Insertion, "RSC_MAP_INSERTIONZONE"), (ZoneKind::Extraction, "RSC_MAP_EXTRACTIONZONE")] {
        let d = map_draws(&view(), RECT, &[], &[Mark::Zone { kind, rect: [[-200.0, -100.0], [200.0, 100.0]] }], &t);
        assert_eq!(count(&d, key(&t, k), is_line), 8, "{k}: the box and one a unit larger");
    }
}

#[test]
fn an_objective_draws_in_its_key_colour() {
    let t = tables();
    let d = map_draws(&view(), RECT, &[], &[Mark::Objective { at: [0.0, 100.0] }], &t);
    assert_eq!(count(&d, key(&t, "RSC_MAP_MISSIONOBJECTIVE"), is_fill), 2);
}

#[test]
fn the_border_is_the_teams_colour_then_the_shadow() {
    let t = tables();
    let mut v = view();
    v.team = 3;
    let outlines = |v: &MapView| map_draws(v, RECT, &[], &[], &t).into_iter().filter_map(|d| match d { Draw::Outline { rect, colour } => Some((rect, colour)), _ => None }).collect::<Vec<_>>();
    let gold = key(&t, "RSC_MAP_TEAM_GOLD");
    let shadow = key(&t, "RSC_MAP_SHADOW");
    assert_eq!(outlines(&v), vec![(RECT, gold), ([4.0, 5.0, 153.0, 111.0], gold), ([5.0, 6.0, 151.0, 109.0], gold), ([6.0, 7.0, 149.0, 107.0], shadow)]);
    v.selected = false;
    assert_eq!(outlines(&v), vec![(RECT, gold), ([4.0, 5.0, 153.0, 111.0], shadow)]);
    let d = map_draws(&v, RECT, &[], &[], &t);
    assert_eq!(d[1], Draw::Fill { rect: RECT, colour: key(&t, "RSC_MAP_BACKGROUND") });
}

#[test]
fn the_map_follows_the_watched_man_on_a_real_level() {
    let Some(map) = wire::tests::level("rm05") else { return };
    // Two places on different floors give different levels; every number is one the level has
    let levels: Vec<f32> = map.planning_levels.levels.iter().map(|l| l.level_number).collect();
    let mut seen = Vec::new();
    for room in &map.rooms.rooms {
        for b in room.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb) {
            let e = b.bounds();
            let p = [(e[0] + e[3]) / 2.0, e[1] + 1.0, (e[2] + e[5]) / 2.0];
            for n in levels_at(&map, p) {
                if !seen.contains(&n) {
                    seen.push(n);
                }
            }
        }
    }
    assert!(seen.len() >= 2, "{seen:?}");
    assert!(seen.iter().all(|n| levels.contains(n) || map.rooms.rooms.iter().flat_map(|r| &r.sherman_levels).any(|l| l.floors.contains(n))), "{seen:?}");
}

#[test]
fn players_and_characters_face_the_way_the_game_turns_them() {
    let mut sim = sim();
    // A player's look: the way the game walks them forward, in map space (its z flipped)
    let yaw = 70.0;
    sim.players[0].look.0 = crate::sim::quantize(yaw);
    let f = crate::sim::movement::forward(yaw, 0.0);
    // A character turned toward a point, as the terrorists turn
    let (dx, dz) = (300.0f32, -120.0f32);
    let mut n = terrorist([0.0, 0.0, 0.0], true);
    n.yaw = dx.atan2(dz).to_degrees();
    sim.npcs = vec![n];
    let m = marks(&sim, 0, None, &[], &[(0, false)], false);
    let close = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-2 && (a[1] - b[1]).abs() < 1e-2;
    let Mark::Operator { facing, .. } = &m[0] else { panic!("{m:?}") };
    assert!(close(*facing, [f[0], -f[2]]), "{facing:?} {f:?}");
    let Mark::Character { facing, .. } = &m[1] else { panic!("{m:?}") };
    let l = (dx * dx + dz * dz).sqrt();
    assert!(close(*facing, [dx / l, dz / l]), "{facing:?}");
}

#[test]
fn a_map_watching_another_member_marks_him_first_and_the_player_with_the_rest() {
    let mut sim = sim();
    let mut squad = Squad::new(None);
    let mine = squad.enlist(&mut sim, 0, &[[50.0, 0.0, -350.0]], 1);
    let mut other = Squad::new(None);
    other.team.number = 2;
    let theirs = other.raise_team(&mut sim, &[[200.0, 0.0, 0.0], [260.0, 0.0, 0.0]], 0.0);
    squad.add_team(other);
    let route = [Waypoint { at: [200.0, 0.0, 400.0], action: None, step: 0 }];
    let m = marks_watching(&sim, 0, theirs[1], Some(&squad), (2, &route), &[], false);
    let ops: Vec<(f32, u32)> = m.iter().filter_map(|m| match m { Mark::Operator { at, team, .. } => Some((at[0], *team)), _ => None }).collect();
    assert_eq!(ops[0], (sim.players[theirs[1]].player.pos[0], 2), "the watched man first, in his team's colour");
    assert!(ops.contains(&(0.0, 0)) && ops.contains(&(sim.players[mine[0]].player.pos[0], 0)) && ops.contains(&(sim.players[theirs[0]].player.pos[0], 2)), "{ops:?}");
    assert_eq!(ops.len(), 4, "everyone once");
    let Some(Mark::Route { team, points }) = m.iter().find(|m| matches!(m, Mark::Route { .. })) else { panic!("{m:?}") };
    let feet = sim.players[theirs[1]].player.pos;
    assert_eq!((*team, points[0]), (2, [feet[0], feet[2]]), "his team's route, from where he stands");
    // Watching the player is the map that follows him
    assert_eq!(marks_watching(&sim, 0, 0, Some(&squad), (0, &[]), &[], false), marks(&sim, 0, Some(&squad), &[], &[], false));
}

#[test]
fn under_surveillance_every_person_is_marked_as_one_only_sensed() {
    let mut sim = sim();
    sim.npcs = vec![terrorist([100.0, 0.0, 100.0], true), terrorist([-100.0, 0.0, 100.0], false)];
    assert!(known_to(&sim, 0, None).is_empty());
    sim.surveillance = true;
    assert_eq!(known_to(&sim, 0, None), [(0, false), (1, false)]);
    // Sensed only: on hard the terrorist is neutral
    let m = marks(&sim, 0, None, &[], &known_to(&sim, 0, None), true);
    assert_eq!(m.iter().filter(|m| matches!(m, Mark::Character { kind: Kind::Neutral, .. })).count(), 2, "{m:?}");
}

#[test]
fn the_mission_files_surveillance_line() {
    assert!(crate::mission::surveillance_of("1\t// Is under surveillance?\n"));
    assert!(!crate::mission::surveillance_of("0\t// Is under surveillance?\n"));
    assert!(!crate::mission::surveillance_of("1\t// Is gore disabled?\n"));
}

#[test]
fn a_mans_name_on_the_map_is_his_surname() {
    assert_eq!(map_name("Santiago Arnavisca"), "Arnavisca");
    assert_eq!(map_name("RESERVE RECON"), "RECON");
    assert_eq!(map_name("Ding Van Der Berg, Jr"), "Van Der Berg");
    assert_eq!(map_name("*Big Bird"), "Big Bird");
}

#[test]
fn the_names_length_goes_by_the_maps_scale() {
    let cut = |name, upp| name_at_scale(name, upp);
    assert_eq!(cut("Abcdefghijklmnopqrstuvwxy", 4.9), "Abcdefghijklmnopqrst");
    assert_eq!(cut("Arnavisca", 5.0), "Arnav");
    assert_eq!(cut("Arnavisca", 10.0), "Arn");
    assert_eq!(cut("Arnavisca", 25.0), "A");
    assert_eq!(cut("ASSAD", 10.0), "ASL");
    assert_eq!(cut("Assad", 5.0), "Assad");
}

#[test]
fn every_man_of_the_side_is_named_beside_his_mark() {
    let mut sim = sim();
    let mut squad = Squad::new(None);
    let mine = squad.enlist(&mut sim, 0, &[[50.0, 0.0, -350.0]], 1);
    let mut card = crate::sim::squad::MemberCard { name: "RESERVE RECON".into(), ..Default::default() };
    squad.set_card(0, card.clone());
    card.name = "Santiago Arnavisca".into();
    squad.set_card(mine[0], card);
    let labels = |m: &[Mark]| m.iter().filter_map(|m| match m { Mark::Operator { label, .. } => label.clone(), _ => None }).collect::<Vec<_>>();
    assert_eq!(labels(&marks(&sim, 0, Some(&squad), &[], &[], false)), ["RECON", "Arnavisca"]);
    // Watching his man (an AI's) names them the same
    assert_eq!(labels(&marks_watching(&sim, 0, mine[0], Some(&squad), (0, &[]), &[], false)), ["Arnavisca", "RECON"]);
    // The name is drawn beside the mark in the mark's colour, three letters at the map's first scale
    let t = tables();
    let rect = [0.0, 0.0, 155.0, 113.0];
    let m = marks(&sim, 0, Some(&squad), &[], &[], false);
    let v = view();
    let draws = map_draws(&v, rect, &[], &m, &t);
    let said: Vec<(&str, &str, f32, f32)> = draws.iter().filter_map(|d| match d { Draw::Named { font, text, x, y, .. } => Some((font.as_str(), text.as_str(), *x, *y)), _ => None }).collect();
    let ring = (BODY_RADIUS / v.units_per_pixel(rect[2])).trunc();
    let at = sim.players[0].player.pos;
    let [x, y] = v.local(rect, [at[0] + 1.0 + ring, at[2] + 1.0 + ring]);
    assert_eq!(said[0], ("DEFAULT", "REC", x, y), "{said:?}");
}

// The strip drawn twice the original's size: the name is as long as on the original's map, and twice as big
#[test]
fn a_name_on_an_enlarged_map_is_as_long_and_as_big_as_the_originals() {
    let t = tables();
    let me = Mark::Operator { at: [0.0, 0.0], facing: [0.0, 1.0], team: 0, down: false, label: Some("RECON".into()) };
    let v = MapView { pixel: 2.0, ..view() };
    let rect = [0.0, 0.0, 310.0, 226.0];
    let d = map_draws(&v, rect, &[], &[me], &t);
    let said = d.iter().find_map(|d| match d { Draw::Named { font, text, x, y, unit, .. } => Some((font.as_str(), text.as_str(), *x, *y, *unit)), _ => None });
    let ring = (BODY_RADIUS / 10.0).trunc();
    let [x, y] = v.local(rect, [1.0 + ring, 1.0 + ring]);
    assert_eq!(said, Some(("DEFAULT", "REC", x, y, 2.0)), "{d:?}");
}

#[test]
fn a_friends_decoy_bears_the_name_of_the_man_who_set_it() {
    use crate::equipment::DropKind;
    use crate::gadget::Puck;
    let mut sim = sim();
    let mut squad = Squad::new(None);
    let mate = squad.enlist(&mut sim, 0, &[[50.0, 0.0, -350.0]], 1)[0];
    let foe = sim.add_player([0.0, 0.0, 200.0]).unwrap();
    sim.players[foe].side = Some(crate::sim::Side::Gold);
    for (slot, name) in [(0, "RESERVE RECON"), (mate, "Santiago Arnavisca"), (foe, "Big Bad")] {
        squad.set_card(slot, crate::sim::squad::MemberCard { name: name.into(), ..Default::default() });
    }
    sim.gadgets.pucks.push(Puck::sensor([200.0, 0.0, 0.0], 0));
    for (at, by) in [(100.0, 0), (120.0, mate), (140.0, foe)] {
        sim.gadgets.pucks.push(Puck { kind: DropKind::Decoy, ..Puck::sensor([at, 0.0, 0.0], by) });
    }
    let labels = |sim: &Sim, watched: usize| {
        marks_watching(sim, 0, watched, Some(&squad), (0, &[]), &[], false).into_iter()
            .filter_map(|m| match m { Mark::Character { label, .. } => Some(label), _ => None }).collect::<Vec<_>>()
    };
    let want = [Some("RECON".to_string()), Some("Arnavisca".to_string()), None];
    assert_eq!(labels(&sim, 0), want);
    // Watching the teammate's man: the same
    assert_eq!(labels(&sim, mate), want);
    // The setter down: the name stays
    sim.players[mate].hp = 0.0;
    assert_eq!(labels(&sim, 0), want);
    // Written beside the mark in the mark's own colour
    let t = tables();
    let m = marks(&sim, 0, Some(&squad), &[], &[], false);
    let ally = key(&t, "RSC_MAP_ALLY");
    let named: Vec<String> = map_draws(&view(), RECT, &[], &m, &t).iter()
        .filter_map(|d| match d { Draw::Named { text, colour, .. } if *colour == ally => Some(text.clone()), _ => None }).collect();
    assert_eq!(named, ["REC", "Arn"]);
}

#[test]
fn the_missions_zones_and_objects_are_marked_on_their_floor() {
    use crate::mission::Zone;
    let mut sim = sim();
    let mut map = crate::demo::map();
    let mut upper = map.rooms.rooms[0].clone();
    upper.section_name = "2".into();
    upper.sherman_levels[0].tm_with_aabb[0].aabb = [-500.0, 400.0, -500.0, 500.0, 700.0, 500.0];
    upper.sherman_levels[0].floors = vec![2.0];
    map.rooms.rooms.push(upper);
    map.planning_levels.levels.push(crate::map::PlanningLevel { level_number: 2.0, floor_height: 400.0, room_names: vec!["2".into()] });
    sim.level = Rc::new(map);
    let mut layout = crate::mission::Layout::default();
    layout.insertions = vec![Zone::new([-100.0, 0.0, -400.0], [100.0, 0.0, -300.0]), Zone::new([0.0, 400.0, 0.0], [100.0, 400.0, 100.0]), Zone::new([5.0, 0.0, 5.0], [5.0, 0.0, 5.0])];
    layout.extraction = Some(Zone::new([200.0, 0.0, 200.0], [300.0, 0.0, 250.0]));
    let object = |action: &str, at: [f32; 3]| crate::mission::ObjectiveObject { action: action.into(), name: "x".into(), model: "x.mso".into(), at };
    layout.objects = vec![object("Disarm Bomb", [10.0, 100.0, 20.0]), object("Switch", [30.0, 100.0, 40.0]), object("Plant Bug", [50.0, 500.0, 60.0])];
    sim.set_map_marks(&layout);
    let zones = |sim: &Sim| marks(sim, 0, None, &[], &[], false).into_iter().filter_map(|m| match m { Mark::Zone { kind, rect } => Some((kind, rect)), _ => None }).collect::<Vec<_>>();
    let objects = |sim: &Sim| marks(sim, 0, None, &[], &[], false).into_iter().filter_map(|m| match m { Mark::Objective { at } => Some(at), _ => None }).collect::<Vec<_>>();
    // On the ground floor: its insertion zone and the extraction zone, not the upper one, not a zone
    // that is one point; every object of the floor but the switch
    // The extraction zone first: where two lie on one another the insertion zone's box is the one seen
    assert_eq!(zones(&sim), [(ZoneKind::Extraction, [[200.0, 200.0], [300.0, 250.0]]), (ZoneKind::Insertion, [[-100.0, -400.0], [100.0, -300.0]])]);
    assert_eq!(objects(&sim), [[10.0, 20.0]]);
    // Worked or not: nothing of the work is read
    sim.gadgets.objects = Vec::new();
    assert_eq!(objects(&sim), [[10.0, 20.0]]);
    // Upstairs: the upper ones
    sim.players[0].player.pos = [0.0, 400.0, 0.0];
    assert_eq!(zones(&sim), [(ZoneKind::Insertion, [[0.0, 0.0], [100.0, 100.0]])]);
    assert_eq!(objects(&sim), [[50.0, 60.0]]);
}
