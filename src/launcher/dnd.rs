//! Drag and drop on the flow pages, as data: what is picked up (`Payload`), where it may land (`Target`), and what a
//! drop there does or why it is refused (`rule`). The pages draw the drag and call `apply`; the pad's pick-up in the
//! bar uses the same rules. The launcher's own design (the original has no drag and drop).

use crate::plan::Plan;
use crate::shell::roster_page::{self as rp, Operative, TEAMS};

use super::roster_model;

/// What is being dragged
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    /// An operator card of the OPERATORS grid (his place in the offered list)
    Operator(usize),
    /// A face of the roster bar (his place in the plan's members)
    Face { member: usize },
    /// A GEAR tile: the loadout slot it fits and its file
    Item { slot: usize, file: String },
    /// A saved kit key
    Kit(usize),
    /// A man's whole loadout (the GEAR header's face)
    Loadout(usize),
    /// What a GEAR loadout slot holds, dragged from that slot
    Slot { slot: usize, file: String },
    /// An ammunition segment of a weapon slot: the slot and the kind's word
    Kind { slot: usize, word: String },
}

/// Where it may land
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A team's box on the bar (its header or its empty room)
    Team(usize),
    /// A place of a team on the bar
    Cell { team: usize, place: usize },
    /// The OPERATORS grid
    Grid,
    /// A GEAR loadout slot
    Slot(usize),
    /// The FAVORITES chip
    Favourites,
}

/// What a drop does
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Operator `op` joins `team` at its next place
    Add { op: usize, team: usize },
    /// Operator `op` takes member `member`'s place
    SwapIn { op: usize, member: usize },
    /// Member `member` goes to `place` of his own team (place 0 leads)
    Reorder { member: usize, place: usize },
    /// Member `member` goes to `team`, at `place` (or its end)
    Move { member: usize, team: usize, place: Option<usize> },
    /// Members `member` and `other` change places (a full team)
    Exchange { member: usize, other: usize },
    /// Member `member` leaves the roster
    Remove { member: usize },
    /// Operator `op` is starred or unstarred
    Star { op: usize },
    /// GEAR: the man being kitted takes `file` in his `slot`
    Equip { slot: usize, file: String },
    /// GEAR: `file` goes to `slot` of the men named (a face: one man; a team name: his whole team)
    Give { men: Vec<usize>, slot: usize, file: String },
    /// GEAR: saved kit `kit` is loaded onto the men named
    LoadKit { kit: usize, men: Vec<usize> },
    /// GEAR: member `from`'s whole kit is copied onto member `to`
    CopyKit { from: usize, to: usize },
    /// GEAR: the kind `word` in `slot` for the men named, `of` as many as were meant (`team`: a whole team's drop)
    Kind { men: Vec<usize>, of: usize, team: Option<usize>, slot: usize, word: String },
}

/// A drop's answer: what it does and the DROP label, or why it is refused (empty: no reason to show)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drop {
    Does(Effect, &'static str),
    No(String),
}

/// The drop labels
pub const ADD_HERE: &str = "ADD HERE";
pub const SWAP: &str = "SWAP";
pub const MOVE_HERE: &str = "MOVE HERE";
pub const REMOVE: &str = "REMOVE";
pub const STAR: &str = "STAR";
pub const EQUIP: &str = "EQUIP";
pub const GIVE: &str = "GIVE";
pub const LOAD_KIT: &str = "LOAD KIT";
pub const COPY_KIT: &str = "COPY KIT";
/// GEAR's refusals that are not about a slot: an empty place, a man's own face, a whole team for one man's kit
pub const NO_MAN: &str = "No man in this place";
pub const OWN_KIT: &str = "That is his own kit";
pub const ONE_MAN: &str = "Drop his kit on one man";
/// Why a drop is refused
pub const NOT_FIT: &str = "Not fit for this mission";
pub const ROSTER_FULL: &str = "The roster is full";
pub const NOT_AVAILABLE: &str = "Not available for this mission";

/// What dropping `p` on `t` does: `team_size` the places a team has, `cap` the men the roster holds in all, `names` the
/// teams' words (for "GREEN is full")
pub fn rule(p: &Payload, t: &Target, plan: &Plan, ops: &[Operative], team_size: usize, cap: usize, names: &[String; TEAMS]) -> Drop {
    let none = || Drop::No(String::new());
    let full = |team: usize| Drop::No(format!("{} is full", names[team.min(TEAMS - 1)]));
    match p {
        Payload::Operator(k) => {
            let Some(op) = ops.get(*k) else { return none() };
            if *t == Target::Favourites {
                return Drop::Does(Effect::Star { op: *k }, STAR);
            }
            // A man already on the roster moves as his face would
            if let Some(m) = rp::on_roster(plan, op).filter(|_| !op.reserve) {
                return rule(&Payload::Face { member: m }, t, plan, ops, team_size, cap, names);
            }
            let team = match t {
                Target::Team(team) | Target::Cell { team, .. } if *team < TEAMS => *team,
                _ => return none(),
            };
            if !roster_model::fit(op) {
                return Drop::No(NOT_FIT.to_string());
            }
            // Barred by the mission, or a reserve with no copy left: the dossier's ADD is off for him too
            if op.barred || (op.reserve && rp::free_copy(plan, ops, *k).is_none()) {
                return Drop::No(NOT_AVAILABLE.to_string());
            }
            // On a man's place: he is swapped in there
            if let Target::Cell { place, .. } = t {
                if let Some(&m) = rp::team_members(plan, team).get(*place) {
                    return Drop::Does(Effect::SwapIn { op: *k, member: m }, SWAP);
                }
            }
            if plan.members.len() >= cap {
                return Drop::No(ROSTER_FULL.to_string());
            }
            if !roster_model::has_room(plan, team, team_size) {
                return full(team);
            }
            Drop::Does(Effect::Add { op: *k, team }, ADD_HERE)
        }
        Payload::Face { member } => {
            let Some(m) = plan.members.get(*member) else { return none() };
            let own = usize::try_from(m.team).ok().filter(|t| *t < TEAMS);
            match t {
                Target::Grid => Drop::Does(Effect::Remove { member: *member }, REMOVE),
                // His operative is starred
                Target::Favourites => match rp::operative_of(ops, m) {
                    Some(op) => Drop::Does(Effect::Star { op }, STAR),
                    None => none(),
                },
                Target::Team(team) | Target::Cell { team, .. } if *team < TEAMS => {
                    let place = match t {
                        Target::Cell { place, .. } => Some(*place),
                        _ => None,
                    };
                    let men = rp::team_members(plan, *team);
                    if own == Some(*team) {
                        // His own team: to the place dropped on (past the last: last); his own place, or the box, does nothing
                        let Some(place) = place else { return none() };
                        let to = place.min(men.len().saturating_sub(1));
                        if men.get(to) == Some(member) {
                            return none();
                        }
                        return Drop::Does(Effect::Reorder { member: *member, place: to }, MOVE_HERE);
                    }
                    if roster_model::has_room(plan, *team, team_size) {
                        return Drop::Does(Effect::Move { member: *member, team: *team, place: place.filter(|p| *p < men.len()) }, MOVE_HERE);
                    }
                    // A full team: he and the man on the place (the box: its last man) change places
                    match place.and_then(|p| men.get(p)).or(men.last()) {
                        Some(&other) if own.is_some() => Drop::Does(Effect::Exchange { member: *member, other }, SWAP),
                        _ => full(*team),
                    }
                }
                _ => none(),
            }
        }
        // GEAR's rows (tiles, kit keys, loadouts) are group 06's
        _ => none(),
    }
}

/// What dropping one of GEAR's payloads on `t` does (`rule` for OPERATORS'): `slot_takes` says whether a loadout slot
/// (0 primary .. 4 uniform) can take a file, `kit_used` whether a saved kit slot holds a kit, `slot_words` the slots'
/// words for the refusals, `refusal` why a man's weapon in a slot cannot take a kind of ammunition (None: it can)
#[allow(clippy::too_many_arguments)]
pub fn gear_rule(p: &Payload, t: &Target, plan: &Plan, slot_takes: &dyn Fn(usize, &str) -> bool, kit_used: &dyn Fn(usize) -> bool, slot_words: &[&str; 5], names: &[String; TEAMS], refusal: &dyn Fn(usize, usize, &str) -> Option<String>) -> Drop {
    let none = || Drop::No(String::new());
    // A face is its man; a team name is its men
    let men = |t: &Target| -> Result<Vec<usize>, Drop> {
        match *t {
            Target::Cell { team, place } if team < TEAMS => rp::team_members(plan, team).get(place).map(|m| vec![*m]).ok_or_else(|| Drop::No(NO_MAN.to_string())),
            Target::Team(team) if team < TEAMS => {
                let men = rp::team_members(plan, team);
                if men.is_empty() { Err(Drop::No(format!("{} has no men", names[team]))) } else { Ok(men) }
            }
            _ => Err(none()),
        }
    };
    match p {
        // A loadout slot back on itself: nothing (a re-equip would put the list's numbers over the plan's)
        Payload::Slot { slot, .. } if *t == Target::Slot(*slot) => none(),
        Payload::Item { slot, file } | Payload::Slot { slot, file } => {
            if let Target::Slot(to) = *t {
                // An item fits either item slot; anything else its own slot only
                let same = to == *slot || (matches!(to, 2 | 3) && matches!(slot, 2 | 3));
                if !same || !slot_takes(to, file) {
                    return Drop::No(format!("The {} slot cannot take it", slot_words.get(to).copied().unwrap_or("")));
                }
                return Drop::Does(Effect::Equip { slot: to, file: file.clone() }, EQUIP);
            }
            if !slot_takes(*slot, file) {
                return Drop::No(format!("The {} slot cannot take it", slot_words.get(*slot).copied().unwrap_or("")));
            }
            match men(t) {
                Ok(men) => Drop::Does(Effect::Give { men, slot: *slot, file: file.clone() }, GIVE),
                Err(d) => d,
            }
        }
        Payload::Kit(n) => {
            if !matches!(t, Target::Cell { .. } | Target::Team(_)) {
                return none();
            }
            if !kit_used(*n) {
                return Drop::No(format!("Kit {} is empty", (n + 1) % crate::shell::kit_page::USER_KITS));
            }
            match men(t) {
                Ok(men) => Drop::Does(Effect::LoadKit { kit: *n, men }, LOAD_KIT),
                Err(d) => d,
            }
        }
        Payload::Kind { slot, word } => {
            // A man's face is him alone; a team's name or an empty place is every man of the team who can
            let (team, one) = match *t {
                Target::Cell { team, place } if team < TEAMS => (team, rp::team_members(plan, team).get(place).copied()),
                Target::Team(team) if team < TEAMS => (team, None),
                _ => return none(),
            };
            let meant = one.map_or_else(|| rp::team_members(plan, team), |m| vec![m]);
            let men: Vec<usize> = meant.iter().copied().filter(|&m| refusal(m, *slot, word).is_none()).collect();
            if meant.is_empty() {
                return Drop::No(format!("{} has no men", names[team]));
            }
            if men.is_empty() {
                return Drop::No(match one {
                    Some(m) => refusal(m, *slot, word).unwrap_or_default(),
                    None => format!("No man in {} takes {word}", names[team]),
                });
            }
            Drop::Does(Effect::Kind { men, of: meant.len(), team: one.is_none().then_some(team), slot: *slot, word: word.clone() }, GIVE)
        }
        Payload::Loadout(from) => match (t, men(t)) {
            (Target::Cell { .. }, Ok(m)) if m[0] != *from => Drop::Does(Effect::CopyKit { from: *from, to: m[0] }, COPY_KIT),
            (Target::Cell { .. }, Ok(_)) => Drop::No(OWN_KIT.to_string()),
            (Target::Team(_), _) => Drop::No(ONE_MAN.to_string()),
            (Target::Cell { .. }, Err(d)) => d,
            _ => none(),
        },
        _ => none(),
    }
}

/// Does `e` to the plan's members (an operator's new member made with `kit`); whether anything changed. Adding and
/// swapping in a new man are the page's (they need his kit): they return false here
pub fn apply(e: &Effect, plan: &mut Plan, team_size: usize) -> bool {
    match *e {
        Effect::Reorder { member, place } => {
            let Some(team) = plan.members.get(member).map(|m| m.team) else { return false };
            let mut order: Vec<usize> = rp::team_members(plan, team.max(0) as usize).into_iter().filter(|k| *k != member).collect();
            order.insert(place.min(order.len()), member);
            rp::set_team_order(plan, team, &order);
            true
        }
        Effect::Move { member, team, place } => {
            if !rp::add_to_team_of(plan, member, team, team_size) {
                return false;
            }
            if let Some(p) = place {
                return apply(&Effect::Reorder { member, place: p }, plan, team_size);
            }
            true
        }
        Effect::Exchange { member, other } => {
            let (Some(a), Some(b)) = (plan.members.get(member).map(|m| m.team), plan.members.get(other).map(|m| m.team)) else { return false };
            let order = |plan: &Plan, t: i32| rp::team_members(plan, t.max(0) as usize);
            let (mut oa, mut ob) = (order(plan, a), order(plan, b));
            let (pa, pb) = (oa.iter().position(|k| *k == member), ob.iter().position(|k| *k == other));
            let (Some(pa), Some(pb)) = (pa, pb) else { return false };
            oa[pa] = other;
            ob[pb] = member;
            plan.members[member].team = b;
            plan.members[other].team = a;
            rp::set_team_order(plan, a, &oa);
            rp::set_team_order(plan, b, &ob);
            true
        }
        Effect::Remove { member } => rp::remove_from_roster(plan, member),
        // An operator's new member needs his kit, a star the favourites, GEAR's drops the kit lists: the page's
        Effect::Add { .. } | Effect::SwapIn { .. } | Effect::Star { .. } | Effect::Equip { .. } | Effect::Give { .. } | Effect::LoadKit { .. } | Effect::CopyKit { .. } | Effect::Kind { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Member;

    fn names() -> [String; TEAMS] {
        ["BLUE", "RED", "GREEN", "GOLD"].map(str::to_string)
    }

    fn op(name: &str, health: u8) -> Operative {
        Operative { name: format!("{name}, X"), actor: format!("{name}.act"), specialty: "Assault".to_string(), health, ..Operative::default() }
    }

    /// A plan of the men `teams` holds, each team's in its order
    fn plan_of(teams: &[&[&str]]) -> Plan {
        let mut plan = Plan::default();
        for (t, men) in teams.iter().enumerate() {
            for (slot, m) in men.iter().enumerate() {
                plan.members.push(Member { name: format!("{m}, X"), actor: format!("{m}.act"), team: t as i32, slot: slot as i32, ..Member::default() });
            }
        }
        plan
    }

    #[test]
    fn a_dragged_kind_goes_to_the_men_whose_weapon_takes_it() {
        let plan = plan_of(&[&["A", "B"], &["C"]]);
        let refusal = |m: usize, slot: usize, word: &str| (m != 0).then(|| format!("man {m} has no {word} in slot {slot}"));
        let drop = |t: Target| gear_rule(&Payload::Kind { slot: 1, word: "JHP".to_string() }, &t, &plan, &|_, _| true, &|_| true, &["P", "S", "1", "2", "U"], &names(), &refusal);
        let kind = |men: Vec<usize>, of: usize, team: Option<usize>| Drop::Does(Effect::Kind { men, of, team, slot: 1, word: "JHP".to_string() }, GIVE);
        assert_eq!(drop(Target::Cell { team: 0, place: 0 }), kind(vec![0], 1, None));
        assert_eq!(drop(Target::Cell { team: 0, place: 1 }), Drop::No("man 1 has no JHP in slot 1".to_string()));
        assert_eq!(drop(Target::Team(0)), kind(vec![0], 2, Some(0)));
        assert_eq!(drop(Target::Cell { team: 0, place: 3 }), kind(vec![0], 2, Some(0)), "an empty place is its team");
        assert_eq!(drop(Target::Team(1)), Drop::No("No man in RED takes JHP".to_string()));
        assert_eq!(drop(Target::Team(2)), Drop::No("GREEN has no men".to_string()));
        assert_eq!(drop(Target::Slot(1)), Drop::No(String::new()));
    }

    fn member(plan: &Plan, name: &str) -> usize {
        plan.members.iter().position(|m| m.name.starts_with(name)).unwrap()
    }

    fn team(plan: &Plan, t: usize) -> Vec<String> {
        rp::team_members(plan, t).into_iter().map(|k| plan.members[k].name.split(',').next().unwrap().to_string()).collect()
    }

    const SLOT_WORDS: [&str; 5] = ["PRIMARY", "SECONDARY", "ITEM 1", "ITEM 2", "UNIFORM"];

    /// The lists of a small game: rifles for the primary, pistols for the secondary, items, uniforms; kit 1 saved
    fn gear(p: &Payload, t: &Target, plan: &Plan) -> Drop {
        let takes = |slot: usize, f: &str| match slot {
            0 => f.starts_with("pw_"),
            1 => f.starts_with("sw_"),
            2 | 3 => f.starts_with("ex_"),
            _ => f.ends_with(".eq") && !f.starts_with("ex_"),
        };
        gear_rule(p, t, plan, &takes, &|n| n == 1, &SLOT_WORDS, &names(), &|_, _, _| None)
    }

    #[test]
    fn a_tile_on_a_team_name_gives_to_that_team() {
        let plan = plan_of(&[&["A", "B"], &["C", "D"]]);
        let rifle = Payload::Item { slot: 0, file: "pw_psg1.wpn".to_string() };
        let (c, d) = (member(&plan, "C"), member(&plan, "D"));
        assert_eq!(gear(&rifle, &Target::Team(1), &plan), Drop::Does(Effect::Give { men: vec![c, d], slot: 0, file: "pw_psg1.wpn".to_string() }, GIVE));
        assert_eq!(gear(&rifle, &Target::Cell { team: 1, place: 1 }, &plan), Drop::Does(Effect::Give { men: vec![d], slot: 0, file: "pw_psg1.wpn".to_string() }, GIVE), "a face: that man");
        assert_eq!(gear(&rifle, &Target::Team(2), &plan), Drop::No("GREEN has no men".to_string()));
        assert_eq!(gear(&rifle, &Target::Cell { team: 0, place: 3 }, &plan), Drop::No("No man in this place".to_string()), "an empty place");
        // On the loadout: its own slot equips, another slot says why not
        assert_eq!(gear(&rifle, &Target::Slot(0), &plan), Drop::Does(Effect::Equip { slot: 0, file: "pw_psg1.wpn".to_string() }, EQUIP));
        assert_eq!(gear(&rifle, &Target::Slot(1), &plan), Drop::No("The SECONDARY slot cannot take it".to_string()), "a sniper rifle into the pistol slot");
        // An item fits either item slot
        let frag = Payload::Item { slot: 2, file: "ex_frag.eq".to_string() };
        assert_eq!(gear(&frag, &Target::Slot(3), &plan), Drop::Does(Effect::Equip { slot: 3, file: "ex_frag.eq".to_string() }, EQUIP));
    }

    #[test]
    fn a_kit_key_on_a_face_loads_his_kit_and_a_loadout_on_a_face_copies_it() {
        let plan = plan_of(&[&["A", "B"], &["C"]]);
        let (a, b, c) = (member(&plan, "A"), member(&plan, "B"), member(&plan, "C"));
        assert_eq!(gear(&Payload::Kit(1), &Target::Cell { team: 0, place: 1 }, &plan), Drop::Does(Effect::LoadKit { kit: 1, men: vec![b] }, LOAD_KIT));
        assert_eq!(gear(&Payload::Kit(1), &Target::Team(0), &plan), Drop::Does(Effect::LoadKit { kit: 1, men: vec![a, b] }, LOAD_KIT));
        assert_eq!(gear(&Payload::Kit(2), &Target::Team(0), &plan), Drop::No("Kit 3 is empty".to_string()));
        assert_eq!(gear(&Payload::Loadout(a), &Target::Cell { team: 1, place: 0 }, &plan), Drop::Does(Effect::CopyKit { from: a, to: c }, COPY_KIT));
        assert_eq!(gear(&Payload::Loadout(a), &Target::Cell { team: 0, place: 0 }, &plan), Drop::No("That is his own kit".to_string()), "onto himself: nothing, and why");
        assert_eq!(gear(&Payload::Operator(0), &Target::Team(0), &plan), Drop::No(String::new()), "OPERATORS' payloads are not GEAR's");
    }

    #[test]
    fn a_slot_dropped_back_on_itself_does_nothing_and_refusals_say_why() {
        let plan = plan_of(&[&["A", "B"], &["C"]]);
        let (a, c) = (member(&plan, "A"), member(&plan, "C"));
        let slot = Payload::Slot { slot: 0, file: "pw_x.wpn".to_string() };
        assert_eq!(gear(&slot, &Target::Slot(0), &plan), Drop::No(String::new()), "back on itself: nothing");
        assert_eq!(gear(&slot, &Target::Cell { team: 1, place: 0 }, &plan), Drop::Does(Effect::Give { men: vec![c], slot: 0, file: "pw_x.wpn".to_string() }, GIVE));
        assert_eq!(gear(&slot, &Target::Slot(1), &plan), Drop::No("The SECONDARY slot cannot take it".to_string()));
        assert_eq!(gear(&Payload::Kit(1), &Target::Cell { team: 0, place: 3 }, &plan), Drop::No("No man in this place".to_string()));
        assert_eq!(gear(&Payload::Loadout(a), &Target::Team(1), &plan), Drop::No("Drop his kit on one man".to_string()));
    }

    #[test]
    fn a_card_on_a_team_adds_him_at_its_next_place() {
        let plan = plan_of(&[&["A"], &["B"]]);
        let ops = vec![op("A", 0), op("B", 0), op("C", 0)];
        assert_eq!(rule(&Payload::Operator(2), &Target::Team(2), &plan, &ops, 4, 8, &names()), Drop::Does(Effect::Add { op: 2, team: 2 }, ADD_HERE));
        // An empty place of a team is the team's next place
        assert_eq!(rule(&Payload::Operator(2), &Target::Cell { team: 0, place: 3 }, &plan, &ops, 4, 8, &names()), Drop::Does(Effect::Add { op: 2, team: 0 }, ADD_HERE));
        // A man already on the roster dragged from his card moves as his face would
        assert_eq!(rule(&Payload::Operator(0), &Target::Team(1), &plan, &ops, 4, 8, &names()), Drop::Does(Effect::Move { member: 0, team: 1, place: None }, MOVE_HERE));
    }

    #[test]
    fn a_card_on_a_mans_cell_swaps_in() {
        let plan = plan_of(&[&["A", "B"]]);
        let ops = vec![op("A", 0), op("B", 0), op("C", 0)];
        let b = member(&plan, "B");
        assert_eq!(rule(&Payload::Operator(2), &Target::Cell { team: 0, place: 1 }, &plan, &ops, 4, 8, &names()), Drop::Does(Effect::SwapIn { op: 2, member: b }, SWAP));
    }

    #[test]
    fn a_face_on_his_own_team_reorders_and_place_1_leads() {
        let mut plan = plan_of(&[&["A", "B", "C"]]);
        let ops: Vec<Operative> = Vec::new();
        let c = member(&plan, "C");
        let d = rule(&Payload::Face { member: c }, &Target::Cell { team: 0, place: 0 }, &plan, &ops, 4, 8, &names());
        assert_eq!(d, Drop::Does(Effect::Reorder { member: c, place: 0 }, MOVE_HERE));
        let Drop::Does(e, _) = d else { unreachable!() };
        assert!(apply(&e, &mut plan, 4));
        assert_eq!(team(&plan, 0), ["C", "A", "B"], "the first place leads");
        // To an empty place past the last: he goes last
        let a = member(&plan, "A");
        let Drop::Does(e, _) = rule(&Payload::Face { member: a }, &Target::Cell { team: 0, place: 3 }, &plan, &ops, 4, 8, &names()) else { panic!() };
        apply(&e, &mut plan, 4);
        assert_eq!(team(&plan, 0), ["C", "B", "A"]);
        // On his own place, or his own team's box: nothing to do
        assert!(matches!(rule(&Payload::Face { member: a }, &Target::Cell { team: 0, place: 2 }, &plan, &ops, 4, 8, &names()), Drop::No(_)));
        assert!(matches!(rule(&Payload::Face { member: a }, &Target::Team(0), &plan, &ops, 4, 8, &names()), Drop::No(_)));
    }

    #[test]
    fn a_face_on_a_full_team_swaps_the_two() {
        let mut plan = plan_of(&[&["A", "B"], &["C", "D", "E", "F"]]);
        let ops: Vec<Operative> = Vec::new();
        let (b, e) = (member(&plan, "B"), member(&plan, "E"));
        let d = rule(&Payload::Face { member: b }, &Target::Cell { team: 1, place: 2 }, &plan, &ops, 4, 8, &names());
        assert_eq!(d, Drop::Does(Effect::Exchange { member: b, other: e }, SWAP));
        let Drop::Does(x, _) = d else { unreachable!() };
        assert!(apply(&x, &mut plan, 4));
        assert_eq!(team(&plan, 0), ["A", "E"]);
        assert_eq!(team(&plan, 1), ["C", "D", "B", "F"], "each in the other's place");
        // A team with room: he moves to the place he was dropped on
        let mut plan = plan_of(&[&["A", "B"], &["C"]]);
        let b = member(&plan, "B");
        let d = rule(&Payload::Face { member: b }, &Target::Cell { team: 1, place: 0 }, &plan, &ops, 4, 8, &names());
        assert_eq!(d, Drop::Does(Effect::Move { member: b, team: 1, place: Some(0) }, MOVE_HERE));
        let Drop::Does(x, _) = d else { unreachable!() };
        apply(&x, &mut plan, 4);
        assert_eq!((team(&plan, 0), team(&plan, 1)), (vec!["A".to_string()], vec!["B".to_string(), "C".to_string()]));
    }

    #[test]
    fn a_face_on_the_grid_removes_him() {
        let mut plan = plan_of(&[&["A", "B"]]);
        let a = member(&plan, "A");
        let d = rule(&Payload::Face { member: a }, &Target::Grid, &plan, &[], 4, 8, &names());
        assert_eq!(d, Drop::Does(Effect::Remove { member: a }, REMOVE));
        let Drop::Does(x, _) = d else { unreachable!() };
        assert!(apply(&x, &mut plan, 4));
        assert_eq!(team(&plan, 0), ["B"], "the next man leads");
        // A card on the grid does nothing
        assert!(matches!(rule(&Payload::Operator(0), &Target::Grid, &plan, &[op("A", 0)], 4, 8, &names()), Drop::No(_)));
    }

    #[test]
    fn a_full_team_refuses_with_its_name() {
        let plan = plan_of(&[&[], &[], &["A", "B", "C", "D"]]);
        let ops = vec![op("A", 0), op("B", 0), op("C", 0), op("D", 0), op("E", 0)];
        assert_eq!(rule(&Payload::Operator(4), &Target::Team(2), &plan, &ops, 4, 8, &names()), Drop::No("GREEN is full".to_string()));
        // At six a team the size of four has room
        assert!(matches!(rule(&Payload::Operator(4), &Target::Team(2), &plan, &ops, 6, 24, &names()), Drop::Does(..)));
        // A full roster refuses a team box; a man's cell still swaps him in
        let full = plan_of(&[&["A", "B"], &["C", "D"], &["E", "F"], &["G", "H"]]);
        let more: Vec<Operative> = ["A", "B", "C", "D", "E", "F", "G", "H", "I"].iter().map(|n| op(n, 0)).collect();
        assert_eq!(rule(&Payload::Operator(8), &Target::Team(0), &full, &more, 4, 8, &names()), Drop::No(ROSTER_FULL.to_string()));
        assert!(matches!(rule(&Payload::Operator(8), &Target::Cell { team: 0, place: 0 }, &full, &more, 4, 8, &names()), Drop::Does(Effect::SwapIn { .. }, SWAP)));
    }

    #[test]
    fn a_man_the_mission_bars_refuses() {
        let plan = plan_of(&[&["A"]]);
        let mut ops = vec![op("A", 0), op("B", 0)];
        ops[1].barred = true;
        assert_eq!(rule(&Payload::Operator(1), &Target::Team(1), &plan, &ops, 4, 8, &names()), Drop::No(NOT_AVAILABLE.to_string()));
        assert_eq!(rule(&Payload::Operator(1), &Target::Cell { team: 0, place: 0 }, &plan, &ops, 4, 8, &names()), Drop::No(NOT_AVAILABLE.to_string()));
    }

    #[test]
    fn an_unfit_man_refuses() {
        let plan = plan_of(&[&["A"]]);
        let ops = vec![op("A", 0), op("Hurt", 2), op("Dead", 3)];
        for k in [1, 2] {
            assert_eq!(rule(&Payload::Operator(k), &Target::Team(1), &plan, &ops, 4, 8, &names()), Drop::No(NOT_FIT.to_string()));
            assert_eq!(rule(&Payload::Operator(k), &Target::Cell { team: 0, place: 0 }, &plan, &ops, 4, 8, &names()), Drop::No(NOT_FIT.to_string()));
        }
        // The FAVORITES chip takes any man
        assert_eq!(rule(&Payload::Operator(2), &Target::Favourites, &plan, &ops, 4, 8, &names()), Drop::Does(Effect::Star { op: 2 }, STAR));
    }
}
