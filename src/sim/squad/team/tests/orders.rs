//! The owner's logged grenade orders, staged on their own levels: the men where they stood, the look the order was
//! given with, what each carried

use super::super::super::tests::{HUMAN, level, stand};
use super::*;
use crate::sim::squad::RainbowAi;

/// One logged order. `player` is where the player stood, `mates` his team's living men with how many frags and
/// flashbangs each carried, `others` men of other teams standing by
struct Logged {
    name: &'static str,
    map: &'static str,
    player: V3,
    mates: &'static [(V3, u32, u32)],
    others: &'static [V3],
    look: Look,
    kind: Grenade,
    /// Whether the door named stands open
    open: &'static str,
}

#[derive(Clone, Copy)]
enum Look {
    At(V3),
    Door(&'static str),
    Angles(f32, f32),
}

const P11: V3 = [34378.0, 32829.0, 32484.0];
/// Through the 220 wide opening
const WIDE: Look = Look::At([34060.0, 32647.0, 32880.0]);
const DOOR200: &str = "200_doorinthingenwknob01";

const LOGGED: [Logged; 9] = [
    Logged { name: "frag 259.6", map: "rm13", player: [33996.0, 32647.0, 32997.0], mates: &[([33978.0, 32647.0, 33381.0], 3, 3), ([33945.0, 32647.0, 33120.0], 3, 0), ([33947.0, 32647.0, 33250.0], 0, 0)], others: &[P11], look: WIDE, kind: Grenade::FragGrenade, open: "" },
    Logged { name: "frag 275.6", map: "rm13", player: [34384.0, 32767.0, 33262.0], mates: &[([34158.0, 32647.0, 33064.0], 3, 3), ([34394.0, 32767.0, 33145.0], 3, 0), ([34291.0, 32747.0, 33047.0], 0, 0)], others: &[P11], look: WIDE, kind: Grenade::FragGrenade, open: "" },
    Logged { name: "flash 284.9", map: "rm13", player: [34384.0, 32767.0, 33262.0], mates: &[([33871.0, 32647.0, 32971.0], 3, 3), ([34108.0, 32647.0, 33036.0], 3, 0), ([34143.0, 32647.0, 32994.0], 0, 0)], others: &[], look: WIDE, kind: Grenade::Flashbang, open: "" },
    Logged { name: "flash 312.9", map: "rm13", player: [34437.0, 32767.0, 34015.0], mates: &[([34450.0, 32767.0, 33594.0], 3, 3), ([34454.0, 32767.0, 33871.0], 0, 0)], others: &[], look: Look::Door(DOOR200), kind: Grenade::Flashbang, open: "" },
    Logged { name: "frag 322.4", map: "rm13", player: [34324.0, 32767.0, 34106.0], mates: &[([34467.0, 32767.0, 34103.0], 3, 1), ([34456.0, 32767.0, 33872.0], 0, 0)], others: &[], look: Look::Door(DOOR200), kind: Grenade::FragGrenade, open: DOOR200 },
    Logged { name: "frag 325.7", map: "rm13", player: [34324.0, 32767.0, 34106.0], mates: &[([34468.0, 32767.0, 34072.0], 3, 1), ([34407.0, 32767.0, 33981.0], 0, 0)], others: &[], look: Look::Angles(-124.4, -11.7), kind: Grenade::FragGrenade, open: DOOR200 },
    Logged { name: "frag 328.1", map: "rm13", player: [34324.0, 32767.0, 34106.0], mates: &[([34473.0, 32767.0, 34094.0], 3, 1), ([34399.0, 32767.0, 33995.0], 0, 0)], others: &[], look: Look::Angles(-124.4, -11.7), kind: Grenade::FragGrenade, open: DOOR200 },
    Logged { name: "frag 332.6", map: "rm13", player: [34324.0, 32767.0, 34106.0], mates: &[([34473.0, 32767.0, 34094.0], 3, 1), ([34399.0, 32767.0, 33995.0], 0, 0)], others: &[], look: Look::Angles(-124.4, -11.7), kind: Grenade::FragGrenade, open: DOOR200 },
    Logged { name: "frag 217.9", map: "bt02", player: [31159.0, 32764.0, 33631.0], mates: &[([31265.0, 32764.0, 33710.0], 3, 0), ([31351.0, 32764.0, 33532.0], 6, 0), ([31400.0, 32764.0, 33385.0], 0, 0)], others: &[], look: Look::Door("212_door01"), kind: Grenade::FragGrenade, open: "" },
];

/// What an order came to: whether a grenade left a hand, and what the team's log said
struct Came {
    thrown: bool,
    said: Vec<String>,
    /// For an order at a door, the most of the mates past it at one time
    most_in: usize,
    /// The mates past it at the end, and the mates there are
    in_at_end: (usize, usize),
    /// Where each grenade was last seen, past the step's doorway (positive) or short of it, and above it
    bursts: Vec<(f32, f32)>,
    /// The men alive that a frag could hurt where it burst, the player's man and the thrower among them
    endangered: Vec<usize>,
    places: Vec<String>,
}

fn give(c: &Logged) -> Option<Came> {
    give_with(c, |_, _, _| {})
}

/// As `give`, `each` having a hand in every tick: the game, the mates' slots and what the order has come to so far
fn give_with(c: &Logged, mut each: impl FnMut(&mut Sim, &[usize], &Came)) -> Option<Came> {
    let Some((mut sim, mut starts)) = level(c.map) else {
        eprintln!("SKIPPED: {}: no data/map/{}", c.name, c.map);
        return None;
    };
    // The walk grid as a mission has it, from its own start places
    starts.push(c.player);
    crate::recording::Rules::live(&Default::default(), true, &[]).apply(&mut sim);
    sim.npcs.retain(|n| n.mind.is_none());
    // A god is hurt by no frag, and no throw would be called off for him
    sim.god = false;
    sim.players[HUMAN].player = Player::new(c.player);
    let map = format!("data/map/{0}/{0}.map", c.map);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, &map, &starts)));
    let at: Vec<V3> = c.mates.iter().map(|m| m.0).collect();
    let slots = squad.enlist_at(&mut sim, HUMAN, &at, at.len());
    for (&slot, &(p, frags, flashes)) in slots.iter().zip(c.mates) {
        sim.players[slot].player = Player::new(p);
        let mut kit = Vec::new();
        if frags > 0 {
            kit.push((Rc::new(GrenadeDef::frag()), frags));
        }
        if flashes > 0 {
            kit.push((Rc::new(GrenadeDef::flashbang()), flashes));
        }
        sim.equip(slot, &kit);
    }
    sim.equip(HUMAN, &[]);
    for &p in c.others {
        let slot = sim.add_player(p)?;
        sim.players[slot].player = Player::new(p);
    }
    squad.set_ai(RainbowAi::Elite, 7);
    squad.set_plan(2, &[], true);
    let door = |sim: &Sim, name: &str| sim.doors.iter().position(|d| d.name == name).unwrap_or_else(|| panic!("no door {name}"));
    if !c.open.is_empty() {
        // Swung open by the game itself, so that the leaf in the world stands where the state says
        let i = door(&sim, c.open);
        sim.door_states[i].opening = true;
        let idle = vec![Input::default(); sim.players.len()];
        for _ in 0..(4.0 / TICK) as usize {
            sim.tick(&idle, TICK);
        }
        assert!(sim.door_states[i].open > 0.9, "{}: the door swung open: {:?}", c.name, sim.door_states[i]);
    }
    let aim = match c.look {
        Look::At(p) => aim_at(&sim, p),
        Look::Door(name) => {
            let p = sim.doors[door(&sim, name)].center(0.0);
            aim_at(&sim, [p[0], p[1] + 60.0, p[2]])
        }
        Look::Angles(yaw, pitch) => (yaw, pitch),
    };
    sim.players[HUMAN].look = {
        let mut input = Input::default();
        input.set_look(aim.0, aim.1);
        (input.yaw, input.pitch)
    };
    let way = match c.look {
        Look::Door(name) => doorway_near(&sim, sim.doors[door(&sim, name)].center(0.0), c.player),
        _ => None,
    };
    let command = if c.name.starts_with("breach") {
        Command::TeamBreach
    } else if c.kind == Grenade::Flashbang {
        Command::TeamFlash
    } else {
        Command::TeamFrag
    };
    let answer = squad.command_aimed(&mut sim, HUMAN, command, Some(aim), None);
    let mut came = Came { thrown: false, said: vec![answer.to_string()], most_in: 0, in_at_end: (0, slots.len()), bursts: Vec::new(), endangered: Vec::new(), places: Vec::new() };
    let (mut doorway, mut air) = (way.as_ref().map(|w| w.0), None::<V3>);
    let mut seen = 0;
    for _ in 0..(40.0 / TICK) as usize {
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        came.thrown |= !sim.thrown.is_empty();
        doorway = doorway.or_else(|| squad.team.room.as_ref().map(|r| r.0));
        match (sim.thrown.first().map(|t| t.grenade.pos), air.take()) {
            (Some(at), _) => air = Some(at),
            (None, Some(at)) => {
                came.bursts.extend(doorway.map(|d| (d.depth(at), at[1] - d.centre[1])));
                if c.kind == Grenade::FragGrenade {
                    came.endangered.extend(frag_hurt_at(&sim, slots[0], &[at], sim.players[slots[0]].player.pos).map(|hurt| hurt.0));
                }
            }
            _ => {}
        }
        if let Some(d) = &doorway {
            came.most_in = came.most_in.max(slots.iter().filter(|&&s| d.depth(sim.players[s].player.pos) > crate::sim::HIT_RADIUS).count());
        }
        for e in &events {
            if let Event::Flash { point, .. } = e {
                came.said.push(format!("bang at {:?}", point.map(f32::round)));
            }
        }
        for e in &squad.events[seen..] {
            if let AiEvent::Team { detail, .. } = e {
                came.said.push(format!("{:.1} {detail}", sim.time));
            }
        }
        seen = squad.events.len();
        each(&mut sim, &slots, &came);
    }
    if let Some(d) = &doorway {
        came.in_at_end.0 = slots.iter().filter(|&&s| d.depth(sim.players[s].player.pos) > crate::sim::HIT_RADIUS).count();
    }
    if let Some(d) = &doorway {
        came.places.push(format!("door {:?} open {:?}", d.centre, sim.door_states.iter().zip(&sim.doors).filter(|(_, x)| x.name == c.open).map(|(s, _)| (s.open, s.opening)).collect::<Vec<_>>()));
        for &s in &slots {
            let p = sim.players[s].player.pos;
            came.places.push(format!("slot {s} depth {:.0} across {:.0} pos {p:?}", d.depth(p), d.across(p)));
        }
    }
    came.said.extend(squad.entry_steps().iter().map(|(t, _, step)| format!("{t:.1} entry {step}")));
    Some(came)
}

/// The logged orders that end in no throw: in each a man would be in the frag's reach on some way it may fly, from every
/// place the thrower could take. At the door of a hallway the last four are for, the team's look at the frag as it leaves the
/// hand turns down throw after throw too, and how he leans as he throws decides whether one passes before the step is given
/// up: with the original's peek (`Sim::peek_rules`) one does, from the fifth place he tries, and hurts nobody
/// With bodies clear of the walls (`Sim::body_clearance`) the one thrower of the third order stands a little farther out: each
/// throw he tries would hurt him, and the team goes in without one
const HELD: [&str; 3] = ["frag 259.6", "frag 275.6", "frag 325.7"];

#[test]
fn the_logged_grenade_orders_end_in_a_throw_or_say_why_not() {
    let mut without = Vec::new();
    for c in &LOGGED {
        let Some(came) = give(c) else { return };
        println!("== {}: thrown {}, most in {}, in {:?}, bursts {:?}", c.name, came.thrown, came.most_in, came.in_at_end, came.bursts);
        for p in &came.places {
            println!("   at {p}");
        }
        // (the hallway's plan holds at the 200 door for the player's word after a bang)
        assert!(came.most_in > 0 || came.said.iter().any(|l| l.ends_with("entry Hold")), "{}: no one went in: {:?}", c.name, came.said);
        for l in &came.said {
            println!("   {l}");
        }
        if !came.thrown {
            assert!(came.said.iter().any(|l| l.contains("called off")), "{}: {:?}", c.name, came.said);
            // Called off, the team clears the room all the same: it does not stand before the door
            assert!(came.said.iter().any(|l| l.ends_with("entry Flow")), "{}: {:?}", c.name, came.said);
            without.push(c.name);
        } else {
            let went = if c.kind == Grenade::Flashbang { "a flashbang went in" } else { "a frag grenade went in" };
            assert!(came.said.iter().any(|l| l.ends_with(went)), "{}: {:?}", c.name, came.said);
            assert!(came.bursts.iter().any(|b| b.0 > 0.0), "{}: burst past the doorway: {:?}", c.name, came.bursts);
            assert!(came.endangered.is_empty(), "{}: a frag burst in reach of slots {:?}", c.name, came.endangered);
        }
    }
    println!("thrown in {} of {}", LOGGED.len() - without.len(), LOGGED.len());
    assert_eq!(without, HELD);
}

/// The walk grid has no point in the room behind this door: the men are sent in all the same, and the entry is not done
/// with no one through it
#[test]
fn an_entry_the_walk_grid_has_no_point_for_still_sends_men_in() {
    let Some(came) = give(&LOGGED[8]) else { return };
    assert!(came.most_in >= 2, "{} went in: {:?}", came.most_in, came.said);
}

/// The logged breach order: five mates and the player, who stays outside
const BREACH: Logged = Logged { name: "breach 85.0", map: "bt02", player: [29703.0, 32765.0, 32977.0], mates: &[([30006.0, 32765.0, 32801.0], 0, 0), ([29960.0, 32765.0, 32676.0], 0, 0), ([29937.0, 32765.0, 32808.0], 0, 0), ([29735.0, 32765.0, 32536.0], 0, 0), ([29675.0, 32766.0, 32397.0], 0, 0)], others: &[], look: Look::Door("401_door05"), kind: Grenade::FragGrenade, open: "" };

#[test]
fn a_breach_order_takes_every_man_through_and_holds_the_room() {
    let Some(came) = give(&BREACH) else { return };
    let (inside, all) = came.in_at_end;
    assert_eq!(inside, all, "{:?}", came.said);
}

/// What keeps man `k` of the mates where he stands, from the tick `from` first holds
fn pinned(k: usize, from: impl Fn(&Came) -> bool) -> impl FnMut(&mut Sim, &[usize], &Came) {
    let mut at = None;
    move |sim, slots, came| {
        let man = &mut sim.players[slots[k]].player;
        if at.is_some() || from(came) {
            man.pos = *at.get_or_insert(man.pos);
        }
    }
}

#[test]
fn a_breach_with_a_living_man_left_outside_is_not_done_and_names_him() {
    let Some(came) = give_with(&BREACH, pinned(4, |_| true)) else { return };
    assert!(!came.said.iter().any(|l| l.contains("done after")), "{:?}", came.said);
    assert!(came.said.iter().any(|l| l.contains("still outside")), "{:?}", came.said);
}

/// Cut off on his way to another throwing place, the thrower gives that place up and the search goes on
#[test]
fn a_thrower_cut_off_from_a_throwing_place_tries_the_next() {
    let moving = |c: &Came| c.said.iter().any(|l| l.contains("throws from"));
    let Some(came) = give_with(&LOGGED[8], pinned(0, moving)) else { return };
    assert!(came.said.iter().any(|l| l.contains("throws from")), "{:?}", came.said);
    assert!(!came.said.iter().any(|l| l.contains("could not get back")), "{:?}", came.said);
}

/// Two mates told to throw, the first has let go: run until the log says so
fn thrown_by_a_mate(ai: RainbowAi) -> (Sim, Squad, usize) {
    let (mut sim, mut squad, mate) = ordered_of(2, ai, Grenade::Flashbang, AT_DOOR, 2, BEHIND);
    for _ in 0..(20.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if detail_of(&squad, "info").iter().any(|d| d.contains("threw a")) {
            return (sim, squad, mate);
        }
    }
    panic!("{ai:?}: nothing thrown: {:?}", told(&squad));
}

#[test]
fn a_thrower_the_player_takes_over_after_the_release_leaves_no_order_running() {
    let (mut sim, mut squad, mate) = thrown_by_a_mate(RainbowAi::Elite);
    sim.make_own(HUMAN, mate);
    // The player keeps the grenades in his hand
    for _ in 0..(20.0 / TICK) as usize {
        squad.tick(&mut sim, mate, Input::default());
    }
    assert!(sim.players[mate].equipped_grenade, "the scene does not test the report");
    assert!(detail_of(&squad, "done").iter().any(|d| d.contains("flashbang")), "{:?}", told(&squad));
}

#[test]
fn a_stock_throwers_death_after_the_release_calls_the_step_off() {
    let (mut sim, mut squad, mate) = thrown_by_a_mate(RainbowAi::Original);
    sim.players[mate].hp = 0.0;
    go(&mut sim, &mut squad, 8.0);
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("the thrower is down")), "{:?}", told(&squad));
}

/// The live blast reaches a hostage's body under cover that hides his head
#[test]
fn a_hostage_the_blast_would_reach_under_cover_keeps_the_frag_in_the_hand() {
    let (mut sim, _) = frag_scene();
    sim.players[HUMAN].player.pos = [0.0, 0.0, -900.0];
    let burst = [0.0, 5.0, 300.0];
    let mut hostage = crate::sim::squad::tests::terrorist_at([0.0, 0.0, 600.0]);
    hostage.mind = None;
    sim.npcs.push(hostage);
    let spare = spared(&sim, HUMAN);
    let barred = |sim: &Sim| toss::burst_bars(sim, HUMAN, &spare, burst, sim.players[HUMAN].player.pos);
    // A slab hung before him, down to below his head
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-200.0, 130.0, 570.0], [200.0, 400.0, 580.0])]);
    let eye = spare.iter().find(|m| m.0.is_none()).unwrap().1;
    assert!(!grenade_clear(&sim, burst, eye), "the scene does not test the report");
    let bad = barred(&sim);
    assert!(matches!(bad, Some(toss::Bad::Hurts(None, _) | toss::Bad::Near(None, _))), "his body is in the open: {bad:?}");
    // Past all reach he bars nothing
    sim.npcs[0].pos[2] = 1500.0;
    let spare = spared(&sim, HUMAN);
    assert_eq!(toss::burst_bars(&sim, HUMAN, &spare, burst, sim.players[HUMAN].player.pos), None);
}

// The man running a grenade order says he can't, to his own team

/// The "can't" lines said over `seconds`: who said each
fn cants(sim: &mut Sim, squad: &mut Squad, seconds: f32, mut each: impl FnMut(&mut Sim)) -> Vec<usize> {
    let mut who = Vec::new();
    for _ in 0..(seconds / TICK) as usize {
        go(sim, squad, TICK);
        each(sim);
        who.extend(squad.said.drain(..).filter(|s| s.line == Line::Cant).map(|s| s.speaker));
    }
    who
}

/// The player's team of one mate, told by its plan to throw `grenade` at `at` through the wide door at z = 100, the
/// mate carrying `n`, the player at `player`
fn ordered(ai: RainbowAi, grenade: Grenade, at: V3, n: u32, player: V3) -> (Sim, Squad, usize) {
    ordered_of(1, ai, grenade, at, n, player)
}

/// As `ordered` with `mates` mates, the grenades the first one's
fn ordered_of(mates: usize, ai: RainbowAi, grenade: Grenade, at: V3, n: u32, player: V3) -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = room(mates);
    sim.blast_rules = true;
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-900.0, 0.0, 95.0], [-45.0, 400.0, 105.0]), ([45.0, 0.0, 95.0], [900.0, 400.0, 105.0])]);
    add_wide_door(&mut sim, 100.0);
    sim.door_states[0].open = 1.0;
    sim.players[HUMAN].player = Player::new(player);
    squad.set_plan(0, &[Step::GrenadeRoom { grenade, n: -1, at }], false);
    squad.set_ai(ai, 7);
    squad.set_switches(crate::sim::squad::elite::Switches { entries: false, ..Default::default() });
    let mate = squad.members[0].slot;
    sim.players[mate].player = Player::new([-150.0, 0.0, 0.0]);
    let def = if grenade == Grenade::Flashbang { GrenadeDef::flashbang() } else { GrenadeDef::frag() };
    sim.equip(mate, &[(Rc::new(def), n)]);
    (sim, squad, mate)
}

const AT_DOOR: V3 = [0.0, 0.0, 60.0];
const BEHIND: V3 = [-300.0, 0.0, -200.0];

#[test]
fn a_grenade_order_that_cannot_be_set_up_says_it_cannot() {
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        // No doorway near the point
        let (mut sim, mut squad, mate) = ordered(ai, Grenade::FragGrenade, [700.0, 0.0, 900.0], 3, BEHIND);
        assert_eq!(cants(&mut sim, &mut squad, 2.0, |_| {}), [mate], "no doorway");
        // No one carries it
        let (mut sim, mut squad, mate) = ordered(ai, Grenade::FragGrenade, AT_DOOR, 0, BEHIND);
        assert_eq!(cants(&mut sim, &mut squad, 2.0, |_| {}), [mate], "no carrier");
    }
}

#[test]
fn a_frag_called_off_for_a_man_near_says_it_cannot_once() {
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        // The player stands in the room, where it would land
        let (mut sim, mut squad, mate) = ordered(ai, Grenade::FragGrenade, AT_DOOR, 3, [0.0, 0.0, 350.0]);
        sim.god = false;
        // A small room behind the door: every throw through it ends near him (the floor map's wall is what a stock
        // team's test knows of it)
        sim.sht = Some(strips(vec![strip_at(430.0, -1.0)]));
        sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-900.0, 0.0, 95.0], [-45.0, 400.0, 105.0]), ([45.0, 0.0, 95.0], [900.0, 400.0, 105.0]), ([-900.0, 0.0, 420.0], [900.0, 400.0, 440.0])]);
        let who = cants(&mut sim, &mut squad, 25.0, |_| {});
        let skipped = detail_of(&squad, "skipped");
        assert!(skipped.iter().any(|d| d.contains("called off")), "{ai:?}: {:?} {:?}", detail_of(&squad, "done"), detail_of(&squad, "info"));
        assert_eq!(who, [mate], "{ai:?}: {:?}", told(&squad));
    }
}

#[test]
fn a_thrower_with_none_left_says_he_cannot() {
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        let (mut sim, mut squad, mate) = ordered(ai, Grenade::Flashbang, AT_DOOR, 1, BEHIND);
        let who = cants(&mut sim, &mut squad, 25.0, |sim| sim.equip(mate, &[]));
        assert_eq!(who, [mate], "{:?}", detail_of(&squad, "skipped"));
    }
}

#[test]
fn another_teams_grenade_order_is_not_heard() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: [700.0, 0.0, 900.0] }]);
    assert_eq!(cants(&mut sim, &mut squad, 3.0, |_| {}), Vec::<usize>::new());
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("no doorway")));
}

#[test]
fn a_watched_teams_grenade_order_is_heard() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: [700.0, 0.0, 900.0] }]);
    // The man watched is one of the other team
    squad.observing = true;
    let watched = squad.others[0].members[0].slot;
    let mut heard = 0;
    for _ in 0..(3.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, watched, input);
        heard += squad.said.drain(..).filter(|s| s.line == Line::Cant).count();
    }
    assert_eq!(heard, 1, "{:?}", detail_of(&squad, "skipped"));
}

// A frag is never let go when it is not safe: looked at once more as it leaves the hand

/// An open doorway with the thrower before it, a frag of his drawn, and no one a god
fn frag_scene() -> (Sim, Doorway) {
    let (mut sim, d) = flash_scene(0.0, &[]);
    (sim.blast_rules, sim.god) = (true, false);
    (sim.modern_handling, sim.real_frags, sim.frag_fragments) = (true, true, true);
    sim.equip(HUMAN, &[(Rc::new(GrenadeDef::frag()), 3)]);
    (sim, d)
}

/// Why the frag stays in the hand, looked level through the doorway
fn kept(sim: &Sim, d: &Doorway) -> Option<String> {
    release_bars(sim, HUMAN, d, room::THROW_POWER, [0.0, 0.0, 1.0])
}

#[test]
fn a_frag_stays_in_the_hand_for_a_man_or_a_hostage_where_it_would_go_off() {
    let (mut sim, d) = frag_scene();
    assert_eq!(kept(&sim, &d), None, "the open room");
    let eye = sim.eye(HUMAN);
    let burst = frag_bursts(&sim, HUMAN, eye, [0.0, eye[1], 100.0], room::THROW_POWER)[0];
    let there = [burst[0], 0.0, burst[2]];
    let mut hostage = crate::sim::squad::tests::terrorist_at(there);
    hostage.mind = None;
    sim.npcs.push(hostage);
    assert!(kept(&sim, &d).is_some_and(|w| w.contains("a hostage")), "{:?}", kept(&sim, &d));
    sim.npcs.clear();
    let mate = sim.add_player(there).unwrap();
    assert!(kept(&sim, &d).is_some_and(|w| w.contains(&format!("slot {mate}"))), "{:?}", kept(&sim, &d));
}

#[test]
fn a_guarded_frag_is_kept_and_none_spent() {
    for near in [false, true] {
        let (mut sim, d) = frag_scene();
        if near {
            let eye = sim.eye(HUMAN);
            let burst = frag_bursts(&sim, HUMAN, eye, [0.0, eye[1], 100.0], room::THROW_POWER)[0];
            sim.add_player([burst[0], 0.0, burst[2]]).unwrap();
        }
        let before = sim.players[HUMAN].grenades_left;
        let mut out = false;
        let mut idle = vec![Input::default(); sim.players.len()];
        idle[HUMAN].grenade = true;
        sim.tick(&idle, TICK);
        for k in 0..(3.0 / TICK) as usize {
            sim.players[HUMAN].throw_guard = Some(d);
            let mut inputs = vec![Input::default(); sim.players.len()];
            inputs[HUMAN].fire = k > 60 && k < 120;
            sim.tick(&inputs, TICK);
            out |= !sim.thrown.is_empty();
        }
        assert_eq!(out, !near, "near {near}: {:?}", sim.players[HUMAN].throw_refused);
        assert_eq!(sim.players[HUMAN].grenades_left, before - u32::from(!near));
    }
}

#[test]
fn a_frag_wound_up_by_an_ai_is_put_away_when_the_player_takes_him_over() {
    let (mut sim, _) = frag_scene();
    let mate = sim.add_player([0.0, 0.0, -200.0]).unwrap();
    let p = &mut sim.players[mate];
    (p.elite_played, p.equipped_grenade, p.charge_from) = (true, true, Some(0.0));
    sim.make_own(HUMAN, mate);
    let p = &sim.players[mate];
    assert!(p.charge_from.is_none() && !p.equipped_grenade);
}

// A breached room is held until the player is in it

#[test]
fn a_held_room_is_let_go_only_by_the_player_in_it_or_with_no_player_to_wait_for() {
    // (where the player is, whether he is down, whether he watches, whether the room is still held)
    for (at, down, watching, held) in [
        ([0.0, 0.0, -200.0], false, false, true),
        ([0.0, 0.0, 300.0], false, false, false),
        ([0.0, 400.0, 300.0], false, false, true),
        ([0.0, 0.0, 300.0], true, false, true),
        ([0.0, 0.0, -200.0], false, true, false),
    ] {
        let (mut sim, mut squad) = room(2);
        let d = Doorway { centre: [0.0, 0.0, 100.0], along: [1.0, 0.0, 0.0], normal: [0.0, 0.0, -1.0], width: 90.0 };
        let slot = squad.members[0].slot;
        squad.set_ai(RainbowAi::Elite, 7);
        let at_the_wall = sim.standing_rooms([0.0, 0.0, 300.0], None).0.first().copied().unwrap_or(0);
        squad.hold_room(&sim, vec![Spot { slot, at: [0.0, 0.0, 300.0], face: [0.0, 0.0, 900.0], pitch: false }], d, at_the_wall);
        sim.players[HUMAN].player = Player::new(at);
        if down {
            sim.players[HUMAN].respawn_at = Some(1.0e6);
            sim.players[HUMAN].hp = 0.0;
        }
        squad.observing = watching;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert_eq!(!squad.team.held.is_empty(), held, "at {at:?} down {down} watching {watching}");
    }
}
