use super::super::super::Navigation;
use super::super::super::tests::{HUMAN, level, room, run, stand};
use super::super::{RainbowAi, Switches};
use super::*;
use crate::collision::Player;
use crate::net::bot::yaw_of;
use crate::sim::tactical::planner::ray_clear;
use crate::sim::tactical::sightings::{Sense, Sensed};
use std::path::Path;

/// The box room with the player and three elite members, with the parts `cover` and `reload` on
/// or off, the elite state built
fn team(cover: bool, reload: bool) -> (Sim, Squad) {
    let (mut sim, mut squad) = room(3);
    squad.set_ai(RainbowAi::Elite, 3);
    squad.switches = Switches { cover, reload, ..Switches::default() };
    run(&mut sim, &mut squad, 0.2, stand, |_, _| {});
    (sim, squad)
}

/// The decisions as the squad's members stand, every one of them stopped
fn still(sq: &Squad) -> Vec<Decision> {
    vec![Decision::default(); sq.members.len()]
}

/// Member `k` fights terrorist 0 at `aim`
fn fights(sq: &mut Squad, d: &mut [Decision], k: usize, aim: V3, now: f32) {
    d[k].target = Some((0, aim));
    sq.members[k].target = Some(super::super::super::Held { npc: 0, aim, seen_at: now });
}

fn cover_of(sq: &mut Squad, k: usize) -> &mut CoverState {
    &mut sq.elite.as_mut().expect("elite").minds[k].cover
}

/// Member `k`'s rounds in the gun in the hand, and those to reload it from
fn load(sim: &mut Sim, sq: &Squad, k: usize, ammo: u32, reserve: u32) {
    let p = &mut sim.players[sq.members[k].slot];
    (p.ammo, p.reserve) = (ammo, reserve);
}

/// The rifle and the pistol from the data, with three spare magazines each
fn rifle_and_pistol() -> Option<Vec<(std::rc::Rc<crate::weapon::Weapon>, u32)>> {
    let kit = crate::weapon::read_kit(Path::new("data/kit"), &[("pw_mp5.wpn".to_string(), 3), ("sw_45.wpn".to_string(), 3)]);
    (kit.len() == 2).then_some(kit)
}

#[test]
fn the_reload_call_is_the_dry_line_of_the_radio() {
    assert_eq!(crate::voice::kind_of("dry"), Some(RELOAD_CALL));
}

#[test]
fn a_member_reloads_only_covered_or_unseen() {
    let (mut sim, mut sq) = team(true, true);
    let now = sim.time;
    let far = [0.0, 150.0, 2000.0];
    load(&mut sim, &sq, 0, 0, 90);
    // Empty in a fight with no other gun, seen, and his cover still to come: no reload
    let mut d = still(&sq);
    fights(&mut sq, &mut d, 0, far, now);
    let c = cover_of(&mut sq, 0);
    c.exposure = Some(Exposure { standing: 1, crouched: 1, sectors: 1 });
    c.cover_ask = Some(u32::MAX);
    let up = [0usize, 1, 2];
    reloads(&mut sq, &sim, &up, &mut d);
    assert!(!d[0].reload, "seen and out of cover, he does not reload");
    assert!(cover_of(&mut sq, 0).cover_first.is_some(), "he goes to cover first");
    // At his place of cover: he reloads, and kneels
    let feet = sim.players[sq.members[0].slot].player.pos;
    cover_of(&mut sq, 0).spot = Some(feet);
    let mut d = still(&sq);
    fights(&mut sq, &mut d, 0, far, now);
    reloads(&mut sq, &sim, &up, &mut d);
    assert!(d[0].reload && d[0].crouch, "in cover he reloads, kneeling");
    // Out of cover but unseen: he reloads where he is
    let c = cover_of(&mut sq, 0);
    (c.spot, c.exposure) = (None, Some(Exposure::default()));
    let mut d = still(&sq);
    fights(&mut sq, &mut d, 0, far, now);
    reloads(&mut sq, &sim, &up, &mut d);
    assert!(d[0].reload, "unseen he reloads");
}

#[test]
fn in_a_fight_a_member_reloads_only_when_empty_and_from_cover() {
    let (mut sim, mut sq) = team(true, true);
    let now = sim.time;
    let far = [0.0, 150.0, 2000.0];
    let feet = sim.players[sq.members[0].slot].player.pos;
    cover_of(&mut sq, 0).spot = Some(feet);
    cover_of(&mut sq, 0).exposure = Some(Exposure::default());
    let up = [0usize, 1, 2];
    // One round left: he fights on, in cover or not
    load(&mut sim, &sq, 0, 1, 90);
    let mut d = still(&sq);
    fights(&mut sq, &mut d, 0, far, now);
    reloads(&mut sq, &sim, &up, &mut d);
    assert!(!d[0].reload);
    // Empty, in cover: he reloads
    load(&mut sim, &sq, 0, 0, 90);
    let mut d = still(&sq);
    fights(&mut sq, &mut d, 0, far, now);
    reloads(&mut sq, &sim, &up, &mut d);
    assert!(d[0].reload);
}

#[test]
fn in_a_fight_an_empty_member_takes_out_his_sidearm_and_does_not_reload() {
    let Some(kit) = rifle_and_pistol() else { return };
    let (mut sim, mut sq) = team(true, true);
    let slot = sq.members[0].slot;
    sim.players[slot].arm(&kit, crate::sim::arms::StartModes::default(), false, crate::sim::arms::StartPref::Inherit);
    sim.players[slot].ammo = 0;
    // Seen, out of cover, and in cover alike: the sidearm, no reload
    for spot in [None, Some(sim.players[slot].player.pos)] {
        cover_of(&mut sq, 0).spot = spot;
        cover_of(&mut sq, 0).exposure = Some(Exposure { standing: 1, crouched: 1, sectors: 1 });
        let mut d = still(&sq);
        fights(&mut sq, &mut d, 0, [0.0, 150.0, 2000.0], sim.time);
        reloads(&mut sq, &sim, &[0, 1, 2], &mut d);
        assert!(d[0].gun && !d[0].reload, "spot {spot:?}: gun {} reload {}", d[0].gun, d[0].reload);
    }
    // The key takes the pistol out
    let mut d = still(&sq);
    fights(&mut sq, &mut d, 0, [0.0, 150.0, 2000.0], sim.time);
    reloads(&mut sq, &sim, &[0, 1, 2], &mut d);
    let input = super::super::act::act(&mut sq, &sim, 0, &d[0]);
    assert!(input.gun && !input.reload);
}

#[test]
fn once_the_fight_cools_both_guns_are_topped_up_and_the_primary_is_back() {
    let Some(kit) = rifle_and_pistol() else { return };
    let (mut sim, mut sq) = team(true, true);
    let slot = sq.members[0].slot;
    sim.players[slot].arm(&kit, crate::sim::arms::StartModes::default(), false, crate::sim::arms::StartPref::Inherit);
    let (rifle, pistol) = (kit[0].0.magazine, kit[1].0.magazine);
    // Each under half full: a cooled fight tops up only those
    sim.players[slot].ammo = rifle / 2 - 1;
    sim.players[slot].arms.held[1].ammo = 1;
    run(&mut sim, &mut sq, 12.0, stand, |_, _| {});
    let p = &sim.players[slot];
    assert_eq!(p.arms.current, 0, "the primary in the hand");
    assert_eq!(p.carried().iter().map(|c| c.0).collect::<Vec<_>>(), vec![rifle, pistol], "both full");
}

/// Every member low (two rounds, below the original's 15%) with no fight on: the most members
/// reloading at one tick over `seconds`, and whether all ended full
fn all_low(reload: bool, seconds: f32) -> (usize, bool, Squad) {
    all_at(2, reload, seconds)
}

/// `all_low` with every member's gun holding `rounds`
fn all_at(rounds: u32, reload: bool, seconds: f32) -> (usize, bool, Squad) {
    let (mut sim, mut sq) = team(true, reload);
    for k in 0..3 {
        load(&mut sim, &sq, k, rounds, 90);
    }
    let mut most = 0;
    run(&mut sim, &mut sq, seconds, stand, |sim, sq| {
        most = most.max(sq.members.iter().filter(|m| sim.players[m.slot].reload_until.is_some()).count());
    });
    let full = sq.members.iter().all(|m| sim.players[m.slot].ammo == sim.players[m.slot].arms.magazine(sim.magazine));
    (most, full, sq)
}

#[test]
fn no_two_members_reload_at_once() {
    let (most, full, _) = all_low(true, 9.0);
    assert_eq!(most, 1, "one at a time");
    assert!(full, "and each in turn");
    // The gunner's own reload, with the part off, has them all at it together
    let (most, _, _) = all_low(false, 1.0);
    assert!(most > 1, "{most}");
    // Half full, with no fight on, none of them tops up
    let (most, _, _) = all_at(15, true, 3.0);
    assert_eq!(most, 0, "half full is left as it is");
}

#[test]
fn a_member_who_begins_a_reload_calls_it_out() {
    // Out of a fight each tops up in turn, and none of it is said
    let (_, full, mut sq) = all_low(true, 9.0);
    assert!(full);
    let calls: Vec<usize> = sq.take_said().into_iter().filter(|s| s.line == Line::Kind(RELOAD_CALL)).map(|s| s.speaker).collect();
    assert!(calls.is_empty(), "a cool-down top-up was called out: {calls:?}");
    let (_, _, mut sq) = all_low(false, 3.0);
    assert!(sq.take_said().iter().all(|s| s.line != Line::Kind(RELOAD_CALL)), "the gunner's reload says nothing");
}

/// A reload begun as member 0 fights (`fighting`) or with no fight on, seen through `reloads` the
/// tick it is under way: whether he called it out
fn called_on_begin(fighting: bool) -> bool {
    let (mut sim, mut sq) = team(true, true);
    let up = [0usize, 1, 2];
    let slot = sq.members[0].slot;
    load(&mut sim, &sq, 0, 0, 90);
    let mut d = still(&sq);
    if fighting {
        fights(&mut sq, &mut d, 0, [0.0, 150.0, 2000.0], sim.time);
    }
    sim.players[slot].reload_until = Some(sim.time + 1.0);
    sq.take_said();
    reloads(&mut sq, &sim, &up, &mut d);
    sq.take_said().iter().any(|s| s.line == Line::Kind(RELOAD_CALL) && s.speaker == slot)
}

#[test]
fn a_reload_is_called_out_only_while_the_fight_is_on() {
    assert!(called_on_begin(true), "a reload in the fight goes unsaid");
    assert!(!called_on_begin(false), "a top-up once the fight cooled was called out");
}

/// Member 0, turned away from the others, empty: how far (degrees) members 1 and 2 face from the
/// bearing to the point he faced, a second into his reload
fn sector_off(reload: bool) -> Vec<f32> {
    let (mut sim, mut sq) = team(true, reload);
    let slot = sq.members[0].slot;
    let facing = sq.elite.as_ref().unwrap().minds[1].facing().0;
    sq.elite.as_mut().unwrap().minds[0].gunner.face_now(facing + 150.0, 0.0);
    let eye = sim.eye(slot);
    let w = horizontal(facing + 150.0);
    let turned = [eye[0] + w[0] * SECTOR_REACH, eye[1], eye[2] + w[2] * SECTOR_REACH];
    load(&mut sim, &sq, 0, 0, 90);
    run(&mut sim, &mut sq, 1.0, stand, |_, _| {});
    assert!(sim.players[slot].reload_until.is_some(), "member 0 is reloading");
    let kept = cover_of(&mut sq, 0).sector;
    assert_eq!(kept.is_some(), reload, "the sector is kept only by the part");
    let sector = kept.unwrap_or(turned);
    let minds = sq.elite.as_ref().unwrap().minds();
    (1..3)
        .map(|k| {
            let at = sim.eye(sq.members[k].slot);
            crate::net::bot::angle_between(minds[k].facing().0, yaw_of(crate::net::bot::sub(sector, at))).abs()
        })
        .collect()
}

#[test]
fn the_others_face_the_reloaders_sector() {
    let off = sector_off(true);
    assert!(off.iter().all(|&a| a <= 20.0), "{off:?}");
    // The original bot's reload turns no one
    let off = sector_off(false);
    assert!(off.iter().any(|&a| a > 20.0), "{off:?}");
}

#[test]
fn with_no_cover_scanned_it_crouches_in_place() {
    for on in [true, false] {
        let (sim, mut sq) = team(on, true);
        let slot = sq.members[0].slot;
        let feet = sim.players[slot].player.pos;
        // A threat heard, which sees him standing from two ways and not crouched
        let at = [feet[0] + 500.0, feet[1], feet[2]];
        sq.sightings.as_mut().expect("the record").sense(Sensed { by: slot, how: Sense::Heard, npc: None, at, now: sim.time, room: None });
        let c = cover_of(&mut sq, 0);
        (c.exposure, c.spot) = (Some(Exposure { standing: 2, crouched: 0, sectors: 2 }), None);
        let mut d = still(&sq);
        d[0].stop = false;
        d[0].goal = Some(sim.players[HUMAN].player.pos);
        if on {
            let s = score(&mut sq, &sim, 0);
            assert!(matches!(s, Some((Behaviour::TakeCover, w)) if w > WANTS), "{s:?}");
            d[0].legs = Behaviour::TakeCover;
        }
        apply(&mut sq, &sim, &mut d);
        assert_eq!((d[0].crouch, d[0].stop), (on, on), "cover {on}");
    }
}

// A plan's leg is no order of the player's: a man held on it by fire takes cover or crouches, one on the player's
// own go does not
#[test]
fn a_man_held_on_his_plan_by_fire_takes_cover_though_the_team_is_sent_somewhere() {
    for held in [true, false] {
        let (sim, mut sq) = team(true, true);
        let slot = sq.members[0].slot;
        let feet = sim.players[slot].player.pos;
        let at = [feet[0] + 500.0, feet[1], feet[2]];
        sq.sightings.as_mut().expect("the record").sense(Sensed { by: slot, how: Sense::Heard, npc: None, at, now: sim.time, room: None });
        sq.order = super::super::super::Order::Go { point: at, reached: false };
        sq.elite.as_mut().expect("elite").minds[0].pinned.held = held;
        let c = cover_of(&mut sq, 0);
        (c.exposure, c.spot) = (Some(Exposure { standing: 2, crouched: 0, sectors: 2 }), None);
        let s = score(&mut sq, &sim, 0);
        assert_eq!(s.is_some(), held, "{s:?}");
    }
}

#[test]
fn with_cover_and_reload_off_the_gunner_reloads_as_before() {
    // 25 of 30 left: the gunner (part off) keeps it, and so does the elite (part on), as it is not
    // under half; 14 of 30 the elite tops up, the fight over
    for (reload, ammo, reloads) in [(false, 25, false), (false, 5, true), (true, 25, false), (true, 14, true)] {
        let (mut sim, mut sq) = team(false, reload);
        load(&mut sim, &sq, 0, ammo, 90);
        let mut began = false;
        run(&mut sim, &mut sq, 0.5, stand, |sim, sq| began |= sim.players[sq.members[0].slot].reload_until.is_some());
        assert_eq!(began, reloads, "reload part {reload}, {ammo} rounds");
    }
}

/// On rm05: terrorists, each with places in the open 900 to 1600 from it on its floor, where a
/// member who fought it would find a place of cover (the rule's own choice from the cover map), as
/// far as the lines tell before anyone is there (the faces that count follow where the players
/// stand, so each is checked again with the member there)
fn rm05_open_and_cover(sim: &Sim, sq: &Squad, most: usize) -> Vec<(usize, V3, V3)> {
    let mut out = Vec::new();
    let (Some(t), Some(nav)) = (sq.tactical.as_ref(), sq.nav.as_deref()) else { return out };
    let params = sim.world.params();
    let (stand_eye, crouch_eye) = (params.eye(false), params.eye(true));
    for (i, n) in sim.npcs.iter().enumerate().filter(|(_, n)| n.mind.is_some()) {
        let e = [n.pos[0], n.floor + stand_eye, n.pos[2]];
        let mut tried = 0;
        for (_, p, _) in nav.grid.points() {
            if tried >= 300 || out.len() >= most {
                break;
            }
            let open = (900.0..1600.0).contains(&flat(p, n.pos))
                && (p[1] - n.floor).abs() < 60.0
                && ray_clear(sim, e, [p[0], p[1] + stand_eye, p[2]])
                && ray_clear(sim, e, [p[0], p[1] + crouch_eye, p[2]])
                && sim.world.wall_clearance(&Player::new(p)) >= 0.0;
            if !open {
                continue;
            }
            tried += 1;
            let picks = t.cover.best_against(p, COVER_WALK, &[e], OFFERED, |a, b| ray_clear(sim, a, b));
            if let Some((spot, _)) = choose_place(sq, sim, p, &picks, true, false) {
                out.push((i, p, spot));
            }
        }
        if out.len() >= most {
            break;
        }
    }
    out
}

/// Put member 0 at `at` facing `eye_t`, and the player 80 behind him; false where there is no floor for the player there (a
/// player on the floor below has the man walk down to him)
fn place(sim: &mut Sim, sq: &mut Squad, at: V3, eye_t: V3) -> bool {
    let slot = sq.members[0].slot;
    sim.players[slot].player = Player::new(at);
    let back = crate::util::unit3([at[0] - eye_t[0], 0.0, at[2] - eye_t[2]]);
    let human = [at[0] + back[0] * 80.0, at[1], at[2] + back[2] * 80.0];
    let Some(floor) = sim.world.ground_at(human[0], human[2], at[1] + 40.0).filter(|y| (y - at[1]).abs() < 60.0) else { return false };
    sim.players[HUMAN].player = Player::new([human[0], floor, human[2]]);
    let yaw = yaw_of(crate::net::bot::sub(eye_t, sim.eye(slot)));
    sq.elite.as_mut().unwrap().minds[0].gunner.face_now(yaw, 0.0);
    sq.members[0].gunner.face_now(yaw, 0.0);
    true
}

/// rm05, one elite member and the player in the open in a terrorist's view at range, the member
/// facing it, the terrorist kept where it stands and on its feet: whether the member's legs took
/// cover, and whether at the end no line runs from the terrorist's eye to his
fn cover_at_range(cover: bool) -> Option<(bool, bool)> {
    let (mut sim, spawns) = level("rm05")?;
    let mut sq = Squad::new(Some(Navigation::for_map(&sim, "data/map/rm05/rm05.map", None)));
    assert_eq!(sq.enlist(&mut sim, HUMAN, &spawns, 1).len(), 1);
    sq.set_ai(RainbowAi::Elite, 9);
    // (`push` off: these measure where he stands, not a man who walks as he fires)
    sq.switches = Switches { cover, react: false, push: false, ..Switches::default() };
    run(&mut sim, &mut sq, 0.1, stand, |_, _| {});
    let st = sq.tactical.as_mut().expect("elite keeps the maps");
    let grid = st.nav.clone();
    st.cover.scan_all(&sim.world, &grid.grid);
    let all = sim.npcs.clone();
    let slot = sq.members[0].slot;
    let (eye, crouch) = (sim.world.params().eye(false), sim.world.params().eye(true));
    let eye_of = |n: &crate::sim::characters::Npc| [n.pos[0], n.floor + eye, n.pos[2]];
    // Every face counts while the places are looked for, as no one stands there yet
    sim.world.set_active_rooms(None);
    let found = rm05_open_and_cover(&sim, &sq, 40);
    // The first place that holds with the member there
    let mut chosen = None;
    for &(t, open, spot) in &found {
        sim.npcs = vec![all[t].clone()];
        let eye_t = eye_of(&sim.npcs[0]);
        if !place(&mut sim, &mut sq, open, eye_t) {
            continue;
        }
        let input = stand(&sim);
        sq.tick(&mut sim, HUMAN, input);
        sim.npcs[0] = all[t].clone();
        place(&mut sim, &mut sq, open, eye_t);
        let me = sim.eye(slot);
        let seen = ray_clear(&sim, eye_t, me) && ray_clear(&sim, eye_t, [me[0], open[1] + crouch, me[2]]);
        let hides = !ray_clear(&sim, eye_t, [spot[0], spot[1] + crouch, spot[2]]);
        if seen && hides {
            chosen = Some((t, open, spot));
            break;
        }
    }
    let (t, open, spot) = chosen.unwrap_or_else(|| panic!("of {} places in the open at range with cover near, none held with the member there", found.len()));
    let held = all[t].clone();
    let eye_t = eye_of(&held);
    println!("terrorist at {:?}, member at {open:?}, cover near at {spot:?}", held.pos);
    let mut took = false;
    for _ in 0..(5.0 / crate::sim::TICK) as usize {
        let n = &mut sim.npcs[0];
        (n.pos, n.floor, n.health) = (held.pos, held.floor, held.health);
        let input = stand(&sim);
        sq.tick(&mut sim, HUMAN, input);
        took |= sq.elite.as_ref().unwrap().minds[0].held.is_some_and(|h| h.what == Behaviour::TakeCover);
    }
    let hidden = !ray_clear(&sim, eye_t, sim.eye(slot)) || !ray_clear(&sim, eye_t, [sim.eye(slot)[0], sim.players[slot].player.pos[1] + crouch, sim.eye(slot)[2]]);
    let at = sim.players[slot].player.pos;
    println!("cover {cover}: took cover {took}, hidden {hidden}, at {at:?}, {:.0} from where he stood", flat(at, open));
    Some((took, hidden))
}

#[test]
fn an_elite_member_engaged_at_range_takes_cover_from_the_known_threat() {
    let Some((took, hidden)) = cover_at_range(true) else { return };
    assert!(took && hidden, "took cover {took}, hidden {hidden}");
}

#[test]
fn without_the_part_a_member_engaged_at_range_stays_in_the_open() {
    let Some((took, hidden)) = cover_at_range(false) else { return };
    assert!(!took && !hidden, "took cover {took}, hidden {hidden}");
}

/// The cover map's answer for one member against a few threats, timed: what `best_against` costs
/// on rm05 with the whole map scanned
#[test]
fn best_against_on_rm05_takes_little_time() {
    let Some((mut sim, spawns)) = level("rm05") else { return };
    let mut sq = Squad::new(Some(Navigation::for_map(&sim, "data/map/rm05/rm05.map", None)));
    assert_eq!(sq.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
    sq.set_ai(RainbowAi::Elite, 9);
    run(&mut sim, &mut sq, 0.1, stand, |_, _| {});
    let st = sq.tactical.as_mut().expect("the maps");
    let grid = st.nav.clone();
    st.cover.scan_all(&sim.world, &grid.grid);
    let eye = sim.world.params().eye(false);
    let threats: Vec<V3> = sim.npcs.iter().filter(|n| n.mind.is_some()).take(4).map(|n| [n.pos[0], n.floor + eye, n.pos[2]]).collect();
    let near = sim.players[sq.members[0].slot].player.pos;
    let st = sq.tactical.as_ref().unwrap();
    let runs = 50;
    let mut picks = 0;
    // The fastest call: another program's load slows some of them, not the code
    let mut each = f64::INFINITY;
    for _ in 0..runs {
        let t = std::time::Instant::now();
        picks += st.cover.best_against(near, COVER_WALK, &threats, OFFERED, |a, b| ray_clear(&sim, a, b)).len();
        each = each.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    println!("best_against on rm05: {} points, {} threats, {OFFERED} asked: {each:.3} ms the fastest call ({picks} picks)", st.cover.points.len(), threats.len());
    assert!(each < 5.0, "{each:.3} ms");
}

#[test]
fn the_way_out_of_a_line_is_the_nearest_place_that_hides_him() {
    let at = |walk: f32, crouched: bool| {
        let c = CoverCandidate { point: 0, walk, dy: 0.0, hidden_crouched: crouched, hidden_standing: false, doorway_place: false, in_funnel: false, crosses_lane: false };
        (c, [walk, 0.0, 0.0])
    };
    assert_eq!(nearest_hidden(vec![at(900.0, true), at(100.0, false), at(400.0, true)], false), [[400.0, 0.0, 0.0], [900.0, 0.0, 0.0]]);
}

#[test]
fn a_low_man_stands_up_only_for_a_short_way_or_for_standing_cover() {
    let at = |walk: f32, standing: bool| {
        let c = CoverCandidate { point: 0, walk, dy: 0.0, hidden_crouched: true, hidden_standing: standing, doorway_place: false, in_funnel: false, crosses_lane: false };
        (c, [walk, 0.0, 0.0])
    };
    // Far crouch-only cover is left, near cover and standing cover are taken
    assert_eq!(nearest_hidden(vec![at(900.0, false), at(200.0, false), at(700.0, true)], true), [[200.0, 0.0, 0.0], [700.0, 0.0, 0.0]]);
    assert!(nearest_hidden(vec![at(900.0, false)], true).is_empty());
}

#[test]
fn keepup_a_man_who_crouches_for_cover_does_not_swap_back_each_tick() {
    let (mut sim, mut sq) = room(1);
    // A floor with a low wall just ahead of him: it hides him crouched, not standing; the
    // terrorist 15 m off, his gun on safe
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-200.0, 0.0, 50.0], [200.0, 120.0, 70.0])]);
    let slot = sq.members()[0].slot;
    sim.players[slot].player = Player { on_ground: true, ..Player::new([0.0, 0.0, 0.0]) };
    sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([0.0, 0.0, -300.0]) };
    let mut npc = crate::sim::squad::tests::terrorist_at([0.0, 0.0, 1500.0]);
    npc.mind.as_mut().expect("a mind").fire = Some(crate::weapon::Mode::Safety);
    sim.npcs = vec![npc];
    sq.set_ai(RainbowAi::Elite, 3);
    let mut changes = Vec::new();
    for _ in 0..(8.0 / crate::sim::TICK) as usize {
        sim.npcs[0].health = crate::combat::Health::new();
        sim.players[slot].ammo = 30;
        let input = stand(&sim);
        sq.tick(&mut sim, HUMAN, input);
        for e in sq.events.drain(..) {
            if let crate::sim::squad::AiEvent::Behaviour { t, what: what @ ("take_cover" | "follow"), .. } = e {
                changes.push((t, what));
            }
        }
    }
    println!("{changes:?}");
    assert!(changes.iter().any(|c| c.1 == "take_cover"), "he never wanted cover: the scene is wrong");
    assert!(changes.windows(2).all(|w| w[1].0 - w[0].0 >= 1.0), "{changes:?}");
}
