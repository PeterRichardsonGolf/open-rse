//! The launcher's OPERATORS screen, as data: the operatives to show (filtered by specialty and
//! sorted), which team an added man goes to, swapping a man in when the roster is full. Adding,
//! removing, teams and leaders are the planning screen's own (`shell::roster_page`) on a `Plan`;
//! this adds the rules the launcher's screen has on top.

use crate::plan::Plan;
use crate::shell::kit_page::Catalogue;
use crate::shell::roster_page::{self as rp, Operative, MOST_ON_ROSTER, MOST_ON_TEAM, SPECIALTIES, TEAMS};
use crate::shell::tables::Tables;

/// How the card grid is sorted: the game's roster order, his rating, or one statistic, the best first
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OpsSort {
    /// The place of his actor file in the game's roster
    #[default]
    Order,
    /// The mean of his ten skill lines, the best first
    Rating,
    Stat(usize),
}

impl OpsSort {
    /// Roster order, rating, then each of the ten statistics
    pub fn all() -> Vec<OpsSort> {
        [OpsSort::Order, OpsSort::Rating].into_iter().chain((0..rp::STATS.len()).map(OpsSort::Stat)).collect()
    }
}

// The launcher's own tiers (the game has no rating): the mean of the ten skill lines from his actor file
// (Health and Fatigue are not skills), S from 95, A from 85, B from 75, C below
pub const TIER_S: f32 = 95.0;
pub const TIER_A: f32 = 85.0;
pub const TIER_B: f32 = 75.0;
/// The top of the game's skill scale
pub const SKILL_MAX: u32 = 100;

/// The mean of the ten skill lines of his actor file; None when the file lacks one of them
pub fn rating(op: &Operative) -> Option<f32> {
    let mut sum = 0u32;
    for s in op.stats {
        // The game's scale is 0 to 100: a wilder number in a mod's file counts as 100
        sum += s?.min(SKILL_MAX);
    }
    Some(sum as f32 / op.stats.len() as f32)
}

/// His tier letter: S, A, B or C; None when he has no rating
pub fn tier(op: &Operative) -> Option<char> {
    let r = rating(op)?;
    Some(if r >= TIER_S { 'S' } else if r >= TIER_A { 'A' } else if r >= TIER_B { 'B' } else { 'C' })
}

/// The heading of the specialty an operative is under: the one whose text his profile gives, else the first
pub fn specialty_of(op: &Operative, headings: &[String]) -> usize {
    let spec = op.specialty.to_ascii_uppercase();
    headings.iter().position(|h| *h == spec).filter(|g| *g < SPECIALTIES.len()).unwrap_or(0)
}

/// How many available operatives each specialty has
pub fn specialty_counts(ops: &[Operative], headings: &[String]) -> [usize; 5] {
    let mut n = [0; 5];
    for o in ops.iter().filter(|o| !o.hidden) {
        n[specialty_of(o, headings)] += 1;
    }
    n
}

/// Whether an operative can go on a mission: not incapacitated or dead
pub fn fit(op: &Operative) -> bool {
    op.health <= 1
}

/// The cards to show, as places in `ops`: those of a specialty (all when None), of a nationality (`country`, any case;
/// all when None) and, with `favourites`, only those whose actor file it holds; in the game's order or by a statistic
/// (as the card shows it, wounds taken off), the men who are not fit last
pub fn visible(ops: &[Operative], headings: &[String], specialty: Option<usize>, sort: OpsSort, country: Option<&str>, favourites: Option<&std::collections::BTreeSet<String>>) -> Vec<usize> {
    let mut at: Vec<usize> = (0..ops.len())
        .filter(|k| !ops[*k].hidden && specialty.is_none_or(|s| specialty_of(&ops[*k], headings) == s))
        .filter(|k| country.is_none_or(|c| ops[*k].nationality.eq_ignore_ascii_case(c)))
        .filter(|k| favourites.is_none_or(|f| f.iter().any(|a| a.eq_ignore_ascii_case(&ops[*k].actor))))
        .collect();
    match sort {
        OpsSort::Order => {}
        OpsSort::Rating => at.sort_by(|a, b| {
            let (ra, rb) = (rating(&ops[*a]), rating(&ops[*b]));
            // The best first, those without a rating last, ties by name
            rb.partial_cmp(&ra).unwrap_or(std::cmp::Ordering::Equal).then_with(|| ops[*a].name.cmp(&ops[*b].name))
        }),
        OpsSort::Stat(s) => at.sort_by_key(|k| std::cmp::Reverse(rp::shown_stats(&ops[*k])[s].unwrap_or(0))),
    }
    at.sort_by_key(|k| !fit(&ops[*k]));
    at
}

/// The nationalities of the operatives offered, each once (any case, as the first man spells it), in order: the
/// COUNTRY filter's list
pub fn countries(ops: &[Operative]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for o in ops.iter().filter(|o| !o.hidden && !o.nationality.trim().is_empty()) {
        if !out.iter().any(|c| c.eq_ignore_ascii_case(&o.nationality)) {
            out.push(o.nationality.trim().to_string());
        }
    }
    out.sort_by_key(|c| c.to_ascii_lowercase());
    out
}

/// Whether a team of `size` places has room for another
pub fn has_room(plan: &Plan, team: usize, size: usize) -> bool {
    rp::team_members(plan, team).len() < size
}

/// `from` if it has room, else the next team after it that does (round the four); `from` when none does
pub fn next_target(plan: &Plan, from: usize, size: usize) -> usize {
    (0..TEAMS).map(|k| (from + k) % TEAMS).find(|t| has_room(plan, *t, size)).unwrap_or(from)
}

/// The team after `from` that has room (Y on the card): `from` when no other does
pub fn cycle_target(plan: &Plan, from: usize, size: usize) -> usize {
    (1..TEAMS).map(|k| (from + k) % TEAMS).find(|t| has_room(plan, *t, size)).unwrap_or(from)
}

/// Add operative `k` to the roster (which holds `cap`) and to `target` (teams of `size`), at its next place; the
/// target after it (a team that is now full passes it on). None when he cannot be added
#[allow(clippy::too_many_arguments)]
pub fn add_to_target(plan: &mut Plan, ops: &[Operative], k: usize, target: usize, size: usize, cap: usize, kit: Option<&str>, cat: &Catalogue, tables: &Tables) -> Option<usize> {
    if !has_room(plan, target, size) || !rp::add_to_roster_up_to(plan, ops, k, kit, cat, tables, cap) {
        return None;
    }
    let member = plan.members.len() - 1;
    if !rp::add_to_team_of(plan, member, target, size) {
        rp::remove_from_roster(plan, member);
        return None;
    }
    Some(next_target(plan, target, size))
}

/// Takes off the men past `size` on a team (each team's last first) and past `cap` in all (the last team's last
/// first); their surnames, in the order they left
pub fn trim(plan: &mut Plan, size: usize, cap: usize) -> Vec<String> {
    let mut left = Vec::new();
    loop {
        let order = bar(plan);
        let over = order.iter().find(|t| t.len() > size).and_then(|t| t.last().copied())
            .or_else(|| (plan.members.len() > cap).then(|| order.iter().rev().find_map(|t| t.last().copied()).unwrap_or(plan.members.len() - 1)));
        let Some(m) = over else { break };
        left.push(surname(&plan.members[m].name));
        rp::remove_from_roster(plan, m);
    }
    left
}

/// A name's surname as the strip shows it: before the comma, in capitals
pub fn surname(name: &str) -> String {
    name.split(',').next().unwrap_or(name).trim().to_ascii_uppercase()
}

/// What the dossier's one button does for an operative
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primary {
    /// ADD TO <team>
    Add(usize),
    /// REMOVE FROM <team> (the member's place, and his team)
    Remove(usize, i32),
    /// SWAP IN: the roster is full
    SwapIn,
    /// Not fit for this mission (dead or incapacitated)
    Unfit,
    /// Barred by the mission, or nothing to do
    None,
}

/// The dossier's button for operative `k`, on a roster that holds `cap`
pub fn primary(plan: &Plan, op: &Operative, ops: &[Operative], k: usize, target: usize, cap: usize) -> Primary {
    if let Some(m) = rp::on_roster(plan, op).filter(|_| !op.reserve) {
        return Primary::Remove(m, plan.members[m].team);
    }
    if !fit(op) {
        return Primary::Unfit;
    }
    if op.barred || (op.reserve && rp::free_copy(plan, ops, k).is_none()) {
        return Primary::None;
    }
    if plan.members.len() >= cap { Primary::SwapIn } else { Primary::Add(target) }
}

/// Put operative `k` in member `member`'s place: his team and his place in it, a fresh kit from
/// the kit file's text. False when `k` cannot be added
pub fn swap_in(plan: &mut Plan, member: usize, ops: &[Operative], k: usize, kit: Option<&str>, cat: &Catalogue, tables: &Tables) -> bool {
    let Some(op) = ops.get(k) else { return false };
    if member >= plan.members.len() || !rp::can_add(plan, op) {
        return false;
    }
    let (name, rating) = if op.reserve {
        let Some(copy) = rp::free_copy(plan, ops, k) else { return false };
        (rp::reserve_name(op, copy), rp::rating(ops, k, copy))
    } else {
        (op.name.clone(), rp::rating(ops, k, 0))
    };
    let mut fresh = rp::new_member(plan, op, name, rating, kit, cat, tables);
    fresh.team = plan.members[member].team;
    fresh.slot = plan.members[member].slot;
    plan.members[member] = fresh;
    true
}

/// The roster as the bar shows it: for each team, its members' places in the plan, the leader first
pub fn bar(plan: &Plan) -> [Vec<usize>; TEAMS] {
    std::array::from_fn(|t| rp::team_members(plan, t))
}

/// Make a member his team's leader: promoted until he is first
pub fn make_leader(plan: &mut Plan, member: usize) -> bool {
    let mut moved = false;
    while rp::can_promote(plan, member) {
        moved |= rp::promote(plan, member);
    }
    moved
}

/// The kit file's text a new man starts from, by his specialty: `dk_custom_<type>_<specialty>.kit` of the data path
pub fn kit_text(dp: &crate::datapath::DataPath, game_type: &str, op: &Operative) -> Option<String> {
    let file = rp::kit_file(game_type, &op.specialty);
    dp.find(&format!("kit/{file}")).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// The kit file's text a man added for a campaign mission starts from: of the five kits of the mission's mission.lst
/// record (`campaign::mission_kits`), the one his specialty's place names (`rp::specialty_index`)
pub fn campaign_kit_text(dp: &crate::datapath::DataPath, kits: &[String], op: &Operative) -> Option<String> {
    let kits: [String; 5] = kits.to_vec().try_into().ok()?;
    let file = rp::default_kit_for(&rp::KitSource::Campaign(kits), &op.specialty);
    dp.find(&format!("kit/{file}")).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::roster_page::Operative;

    fn heads() -> Vec<String> {
        ["ASSAULT", "SNIPER", "RECON", "DEMOLITIONS", "ELECTRONICS"].iter().map(|s| s.to_string()).collect()
    }

    fn op(name: &str, spec: &str, assault: u32, health: u8) -> Operative {
        let mut stats = [None; 10];
        stats[0] = Some(assault);
        Operative { name: name.to_string(), actor: format!("{name}.act"), specialty: spec.to_string(), stats, health, ..Operative::default() }
    }

    fn ops() -> Vec<Operative> {
        vec![
            op("A", "ASSAULT", 80, 0), op("B", "SNIPER", 60, 0), op("C", "ASSAULT", 90, 3), op("D", "RECON", 70, 1),
            op("E", "DEMOLITIONS", 50, 0), op("F", "ASSAULT", 40, 2), op("G", "ELECTRONICS", 30, 0), op("H", "ASSAULT", 20, 0),
            op("I", "ASSAULT", 10, 0), op("J", "SNIPER", 95, 0),
        ]
    }

    fn setup() -> (Plan, Catalogue, Tables) {
        (Plan::default(), Catalogue::of(vec![], vec![], vec![], vec![]), Tables::default())
    }

    #[test]
    fn the_filter_keeps_a_specialty_and_the_unfit_sort_last() {
        let ops = ops();
        let all = visible(&ops, &heads(), None, OpsSort::Order, None, None);
        // C is dead and F incapacitated: both after the rest, in the game's order
        assert_eq!(all, [0, 1, 3, 4, 6, 7, 8, 9, 2, 5]);
        assert_eq!(visible(&ops, &heads(), Some(1), OpsSort::Order, None, None), [1, 9]);
        assert_eq!(specialty_counts(&ops, &heads()), [5, 2, 1, 1, 1]);
    }

    #[test]
    fn a_statistic_sorts_the_best_first() {
        let ops = ops();
        let by = visible(&ops, &heads(), None, OpsSort::Stat(0), None, None);
        assert_eq!(&by[..3], [9, 0, 3]);
        assert_eq!(&by[by.len() - 2..], [2, 5]);
        assert_eq!(OpsSort::all().len(), 12);
    }

    #[test]
    fn the_sort_reads_the_stat_a_wound_has_lowered() {
        let mut ops = ops();
        ops[0].wound = 10;
        let by = visible(&ops, &heads(), None, OpsSort::Stat(0), None, None);
        assert_eq!(by[0], 9);
        assert!(by.iter().position(|k| *k == 0) > by.iter().position(|k| *k == 3));
    }

    #[test]
    fn hidden_operatives_are_not_shown() {
        let mut ops = ops();
        ops[1].hidden = true;
        assert!(!visible(&ops, &heads(), None, OpsSort::Order, None, None).contains(&1));
        assert_eq!(specialty_counts(&ops, &heads())[1], 1);
    }

    #[test]
    fn the_first_added_leads_and_a_full_team_passes_the_target_on() {
        let (mut plan, cat, tables) = setup();
        let ops = ops();
        let mut target = 0;
        for k in [0, 1, 3, 4] {
            target = add_to_target(&mut plan, &ops, k, target, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
            if k != 4 {
                assert_eq!(target, 0, "the target stays until its team is full");
            }
        }
        assert_eq!(target, 1, "four in BLUE: RED is next");
        assert_eq!(bar(&plan)[0].len(), 4);
        assert_eq!(plan.members[bar(&plan)[0][0]].name, "A");
        add_to_target(&mut plan, &ops, 6, 1, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        assert_eq!(plan.members[bar(&plan)[1][0]].name, "G");
    }

    #[test]
    fn a_full_team_cannot_take_another() {
        let (mut plan, cat, tables) = setup();
        let ops = ops();
        for k in [0, 1, 3, 4] {
            add_to_target(&mut plan, &ops, k, 0, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        }
        let before = plan.members.len();
        assert_eq!(add_to_target(&mut plan, &ops, 6, 0, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables), None);
        assert_eq!(plan.members.len(), before, "nothing is left half added");
    }

    #[test]
    fn the_target_cycles_over_teams_with_room() {
        let (mut plan, cat, tables) = setup();
        let ops = ops();
        assert_eq!(cycle_target(&plan, 0, MOST_ON_TEAM), 1);
        assert_eq!(cycle_target(&plan, 3, MOST_ON_TEAM), 0);
        for k in [0, 1, 3, 4] {
            add_to_target(&mut plan, &ops, k, 1, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        }
        assert_eq!(cycle_target(&plan, 0, MOST_ON_TEAM), 2, "RED is full");
        assert_eq!(next_target(&plan, 1, MOST_ON_TEAM), 2);
        assert_eq!(next_target(&plan, 3, MOST_ON_TEAM), 3);
    }

    #[test]
    fn the_dossiers_button_follows_the_state() {
        let (mut plan, cat, tables) = setup();
        let mut ops = ops();
        ops.push(op("K", "RECON", 55, 0));
        assert_eq!(primary(&plan, &ops[0], &ops, 0, 0, MOST_ON_ROSTER), Primary::Add(0));
        assert_eq!(primary(&plan, &ops[2], &ops, 2, 0, MOST_ON_ROSTER), Primary::Unfit);
        add_to_target(&mut plan, &ops, 0, 0, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        assert_eq!(primary(&plan, &ops[0], &ops, 0, 0, MOST_ON_ROSTER), Primary::Remove(0, 0));
        for (k, team) in [(1, 0), (3, 1), (4, 1), (6, 2), (7, 2), (8, 3)] {
            add_to_target(&mut plan, &ops, k, team, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        }
        // Seven in: ADD still. Eight in: a man not on the roster is SWAP IN, a dead man is still unfit
        assert_eq!(primary(&plan, &ops[9], &ops, 9, 3, MOST_ON_ROSTER), Primary::Add(3));
        add_to_target(&mut plan, &ops, 9, 3, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        assert_eq!(primary(&plan, &ops[10], &ops, 10, 3, MOST_ON_ROSTER), Primary::SwapIn);
        assert_eq!(primary(&plan, &ops[2], &ops, 2, 3, MOST_ON_ROSTER), Primary::Unfit);
    }

    #[test]
    fn swapping_in_takes_his_team_and_place_and_a_new_kit() {
        let (mut plan, cat, tables) = setup();
        let ops = ops();
        for (k, team) in [(0, 0), (1, 0), (3, 1), (4, 1), (6, 2), (7, 2), (8, 3), (9, 3)] {
            add_to_target(&mut plan, &ops, k, team, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        }
        assert_eq!(plan.members.len(), 8);
        let leaving = rp_member(&plan, "B");
        plan.members[leaving].kit = "Custom Kit".to_string();
        plan.members[leaving].weapons[0] = "pw_old.wpn".to_string();
        let (team, slot) = (plan.members[leaving].team, plan.members[leaving].slot);
        // Nobody else is free but the unfit and the already added: use a new man
        let mut more = ops.clone();
        more.push(op("K", "RECON", 55, 0));
        assert!(swap_in(&mut plan, leaving, &more, 10, None, &cat, &tables));
        assert_eq!(plan.members.len(), 8);
        let m = &plan.members[leaving];
        assert_eq!((m.name.as_str(), m.team, m.slot), ("K", team, slot));
        assert_ne!(m.weapons[0], "pw_old.wpn");
        assert_eq!(bar(&plan)[0].len(), 2);
        assert!(!swap_in(&mut plan, leaving, &more, 0, None, &cat, &tables), "a man already on the roster cannot swap in");
        assert!(!swap_in(&mut plan, leaving, &more, 2, None, &cat, &tables), "a dead man cannot");
    }

    fn rp_member(plan: &Plan, name: &str) -> usize {
        plan.members.iter().position(|m| m.name == name).unwrap()
    }

    #[test]
    fn the_leader_can_be_made() {
        let (mut plan, cat, tables) = setup();
        let ops = ops();
        for k in [0, 1, 3] {
            add_to_target(&mut plan, &ops, k, 0, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        }
        let third = rp_member(&plan, "D");
        assert!(make_leader(&mut plan, third));
        assert_eq!(plan.members[bar(&plan)[0][0]].name, "D");
        assert!(!make_leader(&mut plan, third), "already first");
    }

    #[test]
    fn removing_a_man_leaves_the_others_in_order() {
        let (mut plan, cat, tables) = setup();
        let ops = ops();
        for k in [0, 1, 3] {
            add_to_target(&mut plan, &ops, k, 0, MOST_ON_TEAM, MOST_ON_ROSTER, None, &cat, &tables).unwrap();
        }
        let m = rp_member(&plan, "B");
        assert!(rp::remove_from_roster(&mut plan, m));
        let names: Vec<&str> = bar(&plan)[0].iter().map(|k| plan.members[*k].name.as_str()).collect();
        assert_eq!(names, ["A", "D"]);
    }

    #[test]
    fn country_and_favourites_filter_the_grid() {
        let headings: Vec<String> = ["ASSAULT", "SNIPER", "RECON", "DEMOLITIONS", "ELECTRONICS"].iter().map(|s| s.to_string()).collect();
        let man = |name: &str, spec: &str, land: &str| Operative { name: name.to_string(), actor: format!("{name}.act"), specialty: spec.to_string(), nationality: land.to_string(), ..Operative::default() };
        let ops = vec![man("A", "Assault", "American"), man("B", "Sniper", "Spanish"), man("C", "Assault", "american"), man("D", "Recon", "German")];
        assert_eq!(visible(&ops, &headings, None, OpsSort::Order, None, None), [0, 1, 2, 3]);
        assert_eq!(visible(&ops, &headings, None, OpsSort::Order, Some("American"), None), [0, 2], "any case");
        let favs: std::collections::BTreeSet<String> = ["b.act".to_string(), "C.act".to_string()].into();
        assert_eq!(visible(&ops, &headings, None, OpsSort::Order, None, Some(&favs)), [1, 2], "favourites by actor file, any case");
        assert_eq!(visible(&ops, &headings, None, OpsSort::Order, Some("AMERICAN"), Some(&favs)), [2], "both at once");
        assert_eq!(visible(&ops, &headings, Some(0), OpsSort::Order, Some("Spanish"), None), Vec::<usize>::new(), "with the specialty");
        // The countries the list offers: each nationality once, as the first man spells it, in order
        assert_eq!(countries(&ops), ["American", "German", "Spanish"]);
    }

    fn skilled(name: &str, lines: [Option<u32>; 10]) -> Operative {
        Operative { name: name.to_string(), actor: format!("{name}.act"), specialty: "ASSAULT".to_string(), stats: lines, ..Operative::default() }
    }

    #[test]
    fn rating_is_the_mean_of_the_ten_skill_lines_and_tiers_follow_it() {
        let clark = skilled("Clark", [Some(100); 10]);
        assert_eq!(rating(&clark), Some(100.0));
        assert_eq!(tier(&clark), Some('S'));
        let mut a = [Some(90); 10];
        a[0] = Some(80);
        assert_eq!(tier(&skilled("A", a)), Some('A'));
        assert_eq!(tier(&skilled("B", [Some(75); 10])), Some('B'));
        assert_eq!(tier(&skilled("C", [Some(74); 10])), Some('C'));
        assert_eq!(tier(&skilled("S95", [Some(95); 10])), Some('S'));
        let mut missing = [Some(100); 10];
        missing[4] = None;
        assert_eq!((rating(&skilled("M", missing)), tier(&skilled("M", missing))), (None, None));
    }

    #[test]
    fn the_rating_sort_puts_the_best_first_ties_by_name_and_men_without_stats_last() {
        let mut none = [Some(100); 10];
        none[9] = None;
        let ops = vec![skilled("Zed", [Some(80); 10]), skilled("Clark", [Some(100); 10]), skilled("Gap", none), skilled("Abe", [Some(80); 10]), skilled("Fit", [Some(90); 10])];
        let order = visible(&ops, &heads(), None, OpsSort::Rating, None, None);
        let names: Vec<&str> = order.iter().map(|k| ops[*k].name.as_str()).collect();
        assert_eq!(names, ["Clark", "Fit", "Abe", "Zed", "Gap"]);
        let game: Vec<usize> = visible(&ops, &heads(), None, OpsSort::Order, None, None);
        assert_eq!(game, [0, 1, 2, 3, 4], "the roster order is the file order");
    }

    #[test]
    fn a_wild_skill_value_cannot_overflow_the_rating() {
        let mut lines = [Some(100); 10];
        lines[0] = Some(u32::MAX);
        let wild = skilled("Wild", lines);
        assert_eq!(rating(&wild), Some(100.0), "a line counts to the game's 100 at most");
        assert_eq!(tier(&wild), Some('S'));
        assert_eq!(rating(&skilled("Odd", [Some(150); 10])), Some(100.0));
    }

    #[test]
    fn a_man_added_in_a_campaign_takes_the_missions_kit_for_his_specialty() {
        let temp = tempfile::tempdir().unwrap();
        let dp = crate::datapath::DataPath::plain(temp.path());
        let dir = dp.roots[0].join("kit");
        std::fs::create_dir_all(&dir).unwrap();
        let kits: Vec<String> = ["dk_recon01.kit", "dk_assault01.kit", "dk_demo01.kit", "dk_elec01.kit", "dk_sniper01.kit"].map(String::from).to_vec();
        for k in &kits {
            std::fs::write(dir.join(k), k.as_str()).unwrap();
        }
        let man = |spec: &str| Operative { specialty: spec.to_string(), ..Operative::default() };
        let kit = |spec: &str| campaign_kit_text(&dp, &kits, &man(spec));
        assert_eq!(kit("Recon").as_deref(), Some("dk_recon01.kit"));
        assert_eq!(kit("DEMOLITIONS").as_deref(), Some("dk_demo01.kit"));
        assert_eq!(kit("Electronics").as_deref(), Some("dk_elec01.kit"));
        assert_eq!(kit("sniper").as_deref(), Some("dk_sniper01.kit"));
        // No specialty the game knows: Assault's
        assert_eq!(kit("Cook").as_deref(), Some("dk_assault01.kit"));
        assert_eq!(campaign_kit_text(&dp, &kits[..2], &man("Sniper")), None, "a record short of kits gives none");
    }

    #[test]
    fn a_man_keeps_the_place_of_the_folder_that_defines_him() {
        let temp = tempfile::tempdir().unwrap();
        let mut roots = Vec::new();
        for (name, files) in [("mod", &["b.act", "d.act"][..]), ("data", &["a.act", "b.act", "c.act"][..])] {
            let dir = temp.path().join(name);
            std::fs::create_dir_all(dir.join("actor")).unwrap();
            for f in files {
                std::fs::write(dir.join("actor").join(f), format!("\"{}, X\"\t// Actor Name\n", f.trim_end_matches(".act").to_uppercase())).unwrap();
            }
            roots.push(dir);
        }
        let dp = crate::datapath::DataPath::from_parts(roots, Vec::new(), temp.path().to_path_buf());
        let (places, _) = rp::slots(&dp);
        // base first: a, b, c, then the mod's b and d: the file in two folders is two places
        assert_eq!(places.iter().map(|s| s.file.as_str()).collect::<Vec<_>>(), ["a.act", "b.act", "c.act", "b.act", "d.act"]);
        let ops = rp::load(&dp);
        let place = |actor: &str| ops.iter().position(|o| o.actor == actor).map(|k| rp::rating(&ops, k, 0)).unwrap();
        assert_eq!((place("a.act"), place("b.act"), place("c.act"), place("d.act")), (0, 3, 2, 4), "b is the mod's, d follows it");
    }
}
