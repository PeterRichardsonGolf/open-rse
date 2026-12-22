//! The order a test session plays its cards in, and how one card follows the one before it.
//!
//! Cards that stage the same level the same way run together, so a loaded level is reused
//! instead of loaded again. Pure functions: nothing here loads or plays anything.

use crate::testrun::{Entry, List, Test};

/// What a scene's level is staged with: two cards with an equal key can share one loaded level
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SetupKey {
    /// Lower case: the level is the same whatever the card's spelling
    pub level: String,
    pub difficulty: u8,
    pub mission: Option<String>,
    pub plan_teams: bool,
    pub team: usize,
    pub terrorists: Option<usize>,
    pub hunt_safe_distance: u32,
    pub hunt_uncapped: bool,
    pub keeps_terrorists: bool,
    /// A game plays by one set of rules, so cards that differ in them are not one game
    pub rules_off: Vec<String>,
}

pub fn setup_key(t: &Test) -> SetupKey {
    SetupKey {
        level: t.level.to_lowercase(),
        difficulty: t.difficulty as u8,
        mission: t.mission.clone(),
        plan_teams: t.plan_teams,
        team: t.team,
        terrorists: t.terrorists,
        hunt_safe_distance: t.hunt_safe_distance,
        hunt_uncapped: t.hunt_uncapped,
        keeps_terrorists: t.keeps_terrorists(),
        rules_off: t.rules_off.clone(),
    }
}

/// How a card's scene starts after the one before it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Another setup: load the level again
    Reload,
    /// The same setup: restart on the loaded level, with no reload
    Reset,
    /// The card says `keep_level` and the setup is the same: the scene carries over as it is
    Carry,
    /// The card is shown on the scene that is up, with no staging: a follower (`same_scene`) right
    /// after its head, or after another follower of the same head
    SameScene,
}

pub fn follow(before: &Test, next: &Test) -> Follow {
    if setup_key(before) != setup_key(next) {
        Follow::Reload
    } else if next.same_scene.as_ref().is_some_and(|head| *head == before.id || before.same_scene.as_ref() == Some(head)) {
        Follow::SameScene
    } else if next.keep_level {
        Follow::Carry
    } else if next.keeps_terrorists() && before.seed_value() != next.seed_value() {
        // The level's terrorists are placed from the seed when the level loads, and a start over
        // keeps where they were placed: another seed needs a new load to be the card's own scene
        Follow::Reload
    } else {
        Follow::Reset
    }
}

/// What the session groups a card by: its setup, and its seed when it keeps the level's
/// terrorists (placed from the seed), so cards that can start over on one loaded level come together
fn group_key(t: &Test) -> (SetupKey, Option<u64>) {
    (setup_key(t), t.keeps_terrorists().then(|| t.seed_value()))
}

fn find<'a>(lists: &'a [List], e: &Entry) -> Option<(&'a List, usize)> {
    let l = lists.iter().find(|l| l.id == e.list)?;
    let i = l.tests.iter().position(|t| t.id == e.test)?;
    Some((l, i))
}

/// The card a card cannot be played without: a follower's head (an earlier card of its list that
/// is not itself a follower), or for a `keep_level` card the one before it in its list, when the
/// two have the same setup (with another setup the level is loaded again, so nothing carries)
pub fn predecessor(lists: &[List], e: &Entry) -> Option<Entry> {
    let (l, i) = find(lists, e)?;
    let t = &l.tests[i];
    let entry = |t: &Test| Entry { list: l.id.clone(), test: t.id.clone() };
    if let Some(head) = &t.same_scene {
        return l.tests[..i].iter().find(|h| h.id == *head && h.same_scene.is_none()).map(entry);
    }
    if !t.keep_level || i == 0 || setup_key(&l.tests[i - 1]) != setup_key(t) {
        return None;
    }
    Some(entry(&l.tests[i - 1]))
}

/// Whether a card is held, or carries on a held card: `held` says so of the card, its predecessor,
/// that card's predecessor and so on (each is earlier in its list, so it ends)
pub fn chain_held(lists: &[List], e: &Entry, held: &dyn Fn(&Entry) -> bool) -> bool {
    let mut at = Some(e.clone());
    while let Some(card) = at {
        if held(&card) {
            return true;
        }
        at = predecessor(lists, &card);
    }
    false
}

/// Every queued card brings its predecessors (a carried card its chain head and the cards
/// between, a follower its head), if not queued already. A chain comes out in one piece, head
/// first, then each card's followers and carried cards in their list's order, even when other
/// cards sit between its cards in `entries`. It does not look at holds: held cards must be taken
/// out after (`chain_held`), or a held card that came back in as a predecessor is played.
pub fn with_predecessors(lists: &[List], entries: &[Entry]) -> Vec<Entry> {
    let mut all: Vec<Entry> = Vec::new();
    for e in entries {
        // The whole chain back to its head (each step goes one card up its list, so it ends)
        let mut chain = vec![e.clone()];
        while let Some(p) = predecessor(lists, chain.last().unwrap()) {
            chain.push(p);
        }
        for c in chain.into_iter().rev() {
            if !all.contains(&c) {
                all.push(c);
            }
        }
    }
    // Put the cards that need one in the set right after it (a head may have several: its
    // followers), each with the cards that need it in turn
    fn place(lists: &[List], all: &[Entry], card: &Entry, out: &mut Vec<Entry>) {
        out.push(card.clone());
        let mut next: Vec<&Entry> = all.iter().filter(|c| predecessor(lists, c).as_ref() == Some(card)).collect();
        next.sort_by_key(|c| find(lists, c).map(|(_, i)| i));
        for c in next {
            place(lists, all, c, out);
        }
    }
    let mut out: Vec<Entry> = Vec::new();
    for head in all.iter().filter(|c| predecessor(lists, c).map_or(true, |p| !all.contains(&p))) {
        place(lists, &all, head, &mut out);
    }
    out
}

/// Cards grouped by level and setup (and seed, for cards that keep the level's terrorists); a
/// chain (a card and the cards that need it right after it: `keep_level` cards, followers) moves
/// as a unit. Groups come in the order their level first appears, then their key; inside a group
/// the order of `entries` stays. Cards no list has go last, in their order
pub fn session_order(lists: &[List], entries: &[Entry]) -> Vec<Entry> {
    let mut units: Vec<Vec<Entry>> = Vec::new();
    for e in entries {
        if let (Some(p), Some(last)) = (predecessor(lists, e), units.last_mut()) {
            if last.contains(&p) {
                last.push(e.clone());
                continue;
            }
        }
        units.push(vec![e.clone()]);
    }
    // A unit's group is its head's key; a card no list has goes last, in its place
    let mut levels: Vec<String> = Vec::new();
    let mut groups: Vec<(SetupKey, Option<u64>)> = Vec::new();
    let rank: Vec<(usize, usize)> = units
        .iter()
        .enumerate()
        .map(|(n, u)| match find(lists, &u[0]) {
            Some((l, i)) => {
                let k = group_key(&l.tests[i]);
                let lv = levels.iter().position(|x| *x == k.0.level).unwrap_or_else(|| {
                    levels.push(k.0.level.clone());
                    levels.len() - 1
                });
                let g = groups.iter().position(|x| *x == k).unwrap_or_else(|| {
                    groups.push(k);
                    groups.len() - 1
                });
                (lv, g)
            }
            None => (usize::MAX, n),
        })
        .collect();
    let mut idx: Vec<usize> = (0..units.len()).collect();
    idx.sort_by_key(|&i| rank[i]);
    idx.into_iter().flat_map(|i| units[i].clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testrun::Step;

    fn list(id: &str, cards: &[(&str, &str, &str)]) -> List {
        let mut s = format!("id = \"{id}\"\nfeature = \"f\"\n");
        for (i, l, x) in cards {
            s.push_str(&format!("[[test]]\nid = \"{i}\"\nrev = 1\ntitle = \"t\"\ncheck = [\"c\"]\nlevel = \"{l}\"\nsteps = [\"wait 1\"]\n{x}\n"));
        }
        List::parse(&s).unwrap()
    }

    fn e(l: &str, t: &str) -> Entry {
        Entry { list: l.into(), test: t.into() }
    }

    fn names(v: &[Entry]) -> Vec<String> {
        v.iter().map(|e| format!("{}/{}", e.list, e.test)).collect()
    }

    #[test]
    fn cards_of_one_level_and_setup_come_together() {
        let a = list("a", &[("a1", "rm05", ""), ("a2", "cl01", "")]);
        let b = list("b", &[("b1", "rm05", ""), ("b2", "cl01", "")]);
        let lists = [a, b];
        let q = vec![e("a", "a1"), e("a", "a2"), e("b", "b1"), e("b", "b2")];
        assert_eq!(names(&session_order(&lists, &q)), ["a/a1", "b/b1", "a/a2", "b/b2"]);
    }

    #[test]
    fn a_carried_card_stays_right_after_its_predecessor() {
        let a = list("a", &[("a1", "rm05", ""), ("a2", "rm05", "keep_level = true"), ("a3", "cl01", "")]);
        let b = list("b", &[("b1", "cl01", ""), ("b2", "rm05", "team = 1")]);
        let lists = [a, b];
        let q = vec![e("a", "a1"), e("a", "a2"), e("a", "a3"), e("b", "b1"), e("b", "b2")];
        assert_eq!(names(&session_order(&lists, &q)), ["a/a1", "a/a2", "b/b2", "a/a3", "b/b1"]);
    }

    #[test]
    fn a_carried_card_brings_the_card_before_it() {
        let a = list("a", &[("a1", "rm05", ""), ("a2", "rm05", "keep_level = true"), ("a3", "rm05", "keep_level = true")]);
        let lists = [a];
        assert_eq!(names(&with_predecessors(&lists, &[e("a", "a3")])), ["a/a1", "a/a2", "a/a3"]);
        assert_eq!(names(&with_predecessors(&lists, &[e("a", "a3"), e("a", "a1")])), ["a/a1", "a/a2", "a/a3"]);
        assert_eq!(predecessor(&lists, &e("a", "a1")), None);
        assert_eq!(predecessor(&lists, &e("a", "a2")), Some(e("a", "a1")));
    }

    #[test]
    fn follow_says_reset_for_the_same_setup_and_carry_for_keep_level() {
        let a = list(
            "a",
            &[("t1", "rm05", "seed = 7"), ("t2", "RM05", "seed = 7"), ("t3", "rm05", "keep_level = true"), ("t4", "cl01", ""), ("t5", "rm05", "team = 2")],
        );
        let t = |i: &str| a.test(i).unwrap().clone();
        assert_eq!(follow(&t("t1"), &t("t2")), Follow::Reset);
        assert_eq!(follow(&t("t2"), &t("t3")), Follow::Carry);
        assert_eq!(follow(&t("t1"), &t("t4")), Follow::Reload);
        assert_eq!(follow(&t("t1"), &t("t5")), Follow::Reload);
        let mut none = t("t1");
        none.steps = vec![Step::Terrorists { keep: false }];
        assert_eq!(follow(&t("t1"), &none), Follow::Reload);
        assert_eq!(follow(&none, &t("t1")), Follow::Reload);
    }

    #[test]
    fn a_chain_stays_contiguous_when_another_card_sits_between_its_cards() {
        let a = list("a", &[("a1", "rm05", ""), ("a2", "rm05", "keep_level = true")]);
        let b = list("b", &[("x", "cl01", "")]);
        let lists = [a, b];
        let q = vec![e("a", "a1"), e("b", "x"), e("a", "a2")];
        let with = with_predecessors(&lists, &q);
        assert_eq!(names(&with), ["a/a1", "a/a2", "b/x"]);
        assert_eq!(names(&session_order(&lists, &with)), ["a/a1", "a/a2", "b/x"]);
    }

    #[test]
    fn a_follower_after_a_follower_is_the_same_scene() {
        let a = list("a", &[("h", "rm05", "seed = 7"), ("f1", "rm05", "same_scene = \"h\""), ("f2", "rm05", "same_scene = \"h\""), ("n", "rm05", "seed = 7")]);
        let t = |i: &str| a.test(i).unwrap().clone();
        assert_eq!(follow(&t("h"), &t("f1")), Follow::SameScene);
        assert_eq!(follow(&t("f1"), &t("f2")), Follow::SameScene, "the second follower's card before is the first follower");
        assert_eq!(follow(&t("h"), &t("f2")), Follow::SameScene);
        assert_eq!(follow(&t("f2"), &t("n")), Follow::Reset);
        assert_eq!(follow(&t("n"), &t("f2")), Follow::Reset, "after a card that is not its head nor a follower of it");
        // A follower brings its head, and comes right after it with the head's other followers
        let lists = [a];
        assert_eq!(names(&with_predecessors(&lists, &[e("a", "f2"), e("a", "n")])), ["a/h", "a/f2", "a/n"]);
        let with = with_predecessors(&lists, &[e("a", "f1"), e("a", "n"), e("a", "f2")]);
        assert_eq!(names(&with), ["a/h", "a/f1", "a/f2", "a/n"]);
        assert_eq!(names(&session_order(&lists, &with)), ["a/h", "a/f1", "a/f2", "a/n"]);
        assert_eq!(predecessor(&lists, &e("a", "f2")), Some(e("a", "h")));
    }

    #[test]
    fn a_card_that_keeps_the_levels_terrorists_reloads_for_another_seed() {
        // Seeded from their ids, as casings.toml's two rm03 cards are: the level's terrorists stand
        // where the first card's seed put them, so the second card loads the level again
        let a = list("a", &[("on", "rm03", ""), ("off", "rm03", ""), ("s1", "rm03", "seed = 3"), ("s2", "rm03", "seed = 3")]);
        let t = |i: &str| a.test(i).unwrap().clone();
        assert_eq!(follow(&t("on"), &t("off")), Follow::Reload);
        assert_eq!(follow(&t("s1"), &t("s2")), Follow::Reset, "the same seed places them the same");
        let (mut n1, mut n2) = (t("on"), t("off"));
        (n1.steps, n2.steps) = (vec![Step::Terrorists { keep: false }], vec![Step::Terrorists { keep: false }]);
        assert_eq!(follow(&n1, &n2), Follow::Reset, "no terrorists: the seed places nothing");
        // A session puts the cards of one seed together, so they start over on one load
        let lists = [a];
        let q = vec![e("a", "s1"), e("a", "on"), e("a", "s2")];
        assert_eq!(names(&session_order(&lists, &q)), ["a/s1", "a/s2", "a/on"]);
        // The real pair
        let casings = crate::testrun::BUILTIN.iter().find(|(n, _)| *n == "casings.toml").map(|(_, t)| List::parse(t).unwrap()).unwrap();
        assert_eq!(follow(casings.test("casings-on-mp5").unwrap(), casings.test("casings-off-by-default").unwrap()), Follow::Reload);
    }

    #[test]
    fn a_carried_card_of_another_setup_carries_nothing() {
        let a = list("a", &[("a1", "rm05", ""), ("a2", "rm05", "keep_level = true\nteam = 2")]);
        let lists = [a];
        assert_eq!(predecessor(&lists, &e("a", "a2")), None, "it reloads, so the card before it is not needed");
        assert_eq!(names(&with_predecessors(&lists, &[e("a", "a2")])), ["a/a2"]);
    }

    #[test]
    fn a_card_whose_chain_holds_a_held_card_is_held() {
        let a = list("a", &[("h", "rm05", "hold = \"x\""), ("k", "rm05", "keep_level = true"), ("f", "rm05", "same_scene = \"h\""), ("x", "rm05", "")]);
        let lists = [a];
        let held = |c: &Entry| c.test == "h";
        assert!(chain_held(&lists, &e("a", "h"), &held));
        assert!(chain_held(&lists, &e("a", "k"), &held));
        assert!(chain_held(&lists, &e("a", "f"), &held));
        assert!(!chain_held(&lists, &e("a", "x"), &held));
    }

    #[test]
    fn the_order_is_a_fixed_one_and_unknown_cards_go_last() {
        let a = list("a", &[("a1", "rm05", ""), ("a2", "cl01", ""), ("a3", "rm05", "keep_level = true"), ("a4", "rm05", "")]);
        let lists = [a];
        let q = vec![e("a", "zz"), e("a", "a2"), e("a", "a1"), e("a", "a3"), e("a", "a4")];
        let want = ["a/a2", "a/a1", "a/a3", "a/a4", "a/zz"];
        assert_eq!(names(&session_order(&lists, &q)), want);
        assert_eq!(names(&session_order(&lists, &q)), want);
    }
}
