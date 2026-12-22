//! The card picker's state: which cards show for the search and the filter, which one is chosen,
//! and the lines the picker draws. Plain data and logic; the in-game picker only draws and feeds keys.

use crate::testrun::{CardLine, Entry, Tone};

/// Which cards the picker lists; `cycle` goes through them in this order
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Failed,
    Changed,
    Level,
    Auto,
}

const FILTERS: [Filter; 5] = [Filter::All, Filter::Failed, Filter::Changed, Filter::Level, Filter::Auto];

impl Filter {
    /// The filter a word names (`failed`, in any case), for the preview
    pub fn parse(word: &str) -> Option<Filter> {
        FILTERS.iter().copied().find(|f| f.name().eq_ignore_ascii_case(word))
    }

    pub fn name(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Failed => "Failed",
            Filter::Changed => "Changed",
            Filter::Level => "Level",
            Filter::Auto => "Auto",
        }
    }
}

/// One card the picker can start
#[derive(Clone, Debug, PartialEq)]
pub struct PickItem {
    pub entry: Entry,
    pub title: String,
    pub level: String,
    /// Failed the last time it was played
    pub failed: bool,
    /// Changed since the tester last passed it
    pub changed: bool,
    /// Has an auto-check
    pub auto: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub items: Vec<PickItem>,
    pub search: String,
    pub filter: Filter,
    /// The level the game is on now, for the `Level` filter
    pub level: String,
    /// The chosen row, counted in `shown()`
    pub at: usize,
    /// The first row the list shows, kept between draws so that the chosen row moves on the screen
    /// by one at a time and the list scrolls only when the choice leaves it
    top: std::cell::Cell<usize>,
}

impl Picker {
    pub fn new(items: Vec<PickItem>, level: &str) -> Picker {
        Picker { items, search: String::new(), filter: Filter::All, level: level.to_string(), at: 0, top: std::cell::Cell::new(0) }
    }

    /// The items that pass the filter and the search, as indexes into `items`
    pub fn shown(&self) -> Vec<usize> {
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(str::to_string).collect();
        self.items.iter().enumerate().filter(|(_, it)| {
            let pass = match self.filter {
                Filter::All => true,
                Filter::Failed => it.failed,
                Filter::Changed => it.changed,
                Filter::Level => it.level == self.level,
                Filter::Auto => it.auto,
            };
            if !pass {
                return false;
            }
            let name = format!("{}/{}", it.entry.list, it.entry.test).to_lowercase();
            let title = it.title.to_lowercase();
            words.iter().all(|w| name.contains(w.as_str()) || title.contains(w.as_str()))
        }).map(|(i, _)| i).collect()
    }

    /// Runs `change`, then keeps the choice on the same item when it still shows, else the first
    fn keeping(&mut self, change: impl FnOnce(&mut Picker)) {
        let before = self.shown().get(self.at).copied();
        change(self);
        let now = self.shown();
        self.at = before.and_then(|b| now.iter().position(|&i| i == b)).unwrap_or(0);
    }

    pub fn typed(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        self.keeping(|p| p.search.push(ch));
    }

    pub fn erase(&mut self) {
        self.keeping(|p| {
            p.search.pop();
        });
    }

    /// The next filter (`step` 1) or the one before (-1), round the ring
    pub fn cycle(&mut self, step: isize) {
        let now = FILTERS.iter().position(|&f| f == self.filter).unwrap_or(0) as isize;
        let to = FILTERS[(now + step).rem_euclid(FILTERS.len() as isize) as usize];
        self.keeping(|p| p.filter = to);
    }

    /// Moves the choice, stopping at the first and last row
    pub fn step(&mut self, rows: isize) {
        let n = self.shown().len();
        if n == 0 {
            self.at = 0;
            return;
        }
        self.at = (self.at as isize + rows).clamp(0, n as isize - 1) as usize;
    }

    /// The chosen row held to the rows there are, the way `lines` draws it
    fn row(&self, n: usize) -> usize {
        self.at.min(n.saturating_sub(1))
    }

    pub fn chosen(&self) -> Option<&Entry> {
        let shown = self.shown();
        let i = *shown.get(self.row(shown.len()))?;
        Some(&self.items[i].entry)
    }

    /// The header, then up to `rows` cards, scrolled so that the chosen one shows and, while it
    /// stays in view, the list stays where it is
    pub fn lines(&self, rows: usize) -> Vec<CardLine> {
        let shown = self.shown();
        let n = shown.len();
        let head = format!(
            "Filter: {}   {} {}   search: {}",
            self.filter.name(),
            n,
            if n == 1 { "card" } else { "cards" },
            self.search
        );
        let mut out = vec![CardLine::new(head.trim_end(), Tone::Head)];
        let at = self.row(n);
        // Scroll only as far as the choice needs, and never past the last full page
        let mut first = self.top.get().min(n.saturating_sub(rows));
        if at < first {
            first = at;
        } else if rows > 0 && at >= first + rows {
            first = at + 1 - rows;
        }
        self.top.set(first);
        for (row, &i) in shown.iter().enumerate().skip(first).take(rows) {
            let it = &self.items[i];
            let mark = if row == at { '>' } else { ' ' };
            let tone = if row == at { Tone::Title } else { Tone::Check };
            out.push(CardLine::new(format!("{} {}/{}  {}", mark, it.entry.list, it.entry.test, it.title), tone));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(list: &str, test: &str, title: &str, level: &str, failed: bool, changed: bool, auto: bool) -> PickItem {
        PickItem {
            entry: Entry { list: list.into(), test: test.into() },
            title: title.into(),
            level: level.into(),
            failed,
            changed,
            auto,
        }
    }

    fn sample() -> Picker {
        Picker::new(vec![
            item("smoke", "door", "Open the door", "rm05", true, false, false),
            item("smoke", "wall", "Shoot the wall", "rm05", false, true, true),
            item("hud", "ammo", "Ammo count", "rm01", true, true, false),
            item("hud", "map", "Tactical map", "rm02", false, false, true),
        ], "rm05")
    }

    fn names(p: &Picker) -> Vec<String> {
        p.shown().iter().map(|&i| p.items[i].entry.test.clone()).collect()
    }

    #[test]
    fn search_needs_every_word() {
        let mut p = sample();
        for c in "SMOKE the".chars() {
            p.typed(c);
        }
        assert_eq!(names(&p), ["door", "wall"]);
        for c in " wall".chars() {
            p.typed(c);
        }
        assert_eq!(names(&p), ["wall"]);
        for _ in 0..5 {
            p.erase();
        }
        assert_eq!(names(&p), ["door", "wall"]);
        // a word may match the title or the list/test name
        p.search = "ammo hud".into();
        assert_eq!(names(&p), ["ammo"]);
        p.search = "count hud/a".into();
        assert_eq!(names(&p), ["ammo"]);
    }

    #[test]
    fn each_filter_keeps_its_cards() {
        let mut p = sample();
        assert_eq!(names(&p).len(), 4);
        p.cycle(1);
        assert_eq!(p.filter, Filter::Failed);
        assert_eq!(names(&p), ["door", "ammo"]);
        p.cycle(1);
        assert_eq!(p.filter, Filter::Changed);
        assert_eq!(names(&p), ["wall", "ammo"]);
        p.cycle(1);
        assert_eq!(p.filter, Filter::Level);
        p.cycle(1);
        assert_eq!(p.filter, Filter::Auto);
        assert_eq!(names(&p), ["wall", "map"]);
        p.cycle(1);
        assert_eq!(p.filter, Filter::All);
        p.cycle(-1);
        assert_eq!(p.filter, Filter::Auto);
    }

    #[test]
    fn the_level_filter_is_the_level_now() {
        let mut p = sample();
        p.filter = Filter::Level;
        assert_eq!(names(&p), ["door", "wall"]);
        p.level = "rm02".into();
        assert_eq!(names(&p), ["map"]);
        p.level = "rm99".into();
        assert!(p.shown().is_empty());
        assert!(p.chosen().is_none());
    }

    #[test]
    fn moving_stops_at_the_ends() {
        let mut p = sample();
        p.step(-1);
        assert_eq!(p.at, 0);
        p.step(2);
        assert_eq!(p.at, 2);
        p.step(10);
        assert_eq!(p.at, 3);
        assert_eq!(p.chosen().unwrap().test, "map");
        p.step(-10);
        assert_eq!(p.at, 0);
        let mut empty = Picker::new(vec![], "rm05");
        empty.step(1);
        assert_eq!(empty.at, 0);
        assert!(empty.chosen().is_none());
    }

    #[test]
    fn the_choice_survives_a_filter_change_when_it_still_shows() {
        let mut p = sample();
        p.step(2); // ammo: failed and changed
        assert_eq!(p.chosen().unwrap().test, "ammo");
        p.cycle(1); // Failed: door, ammo
        assert_eq!(p.chosen().unwrap().test, "ammo");
        assert_eq!(p.at, 1);
        p.cycle(1); // Changed: wall, ammo
        assert_eq!(p.chosen().unwrap().test, "ammo");
        p.cycle(1); // Level rm05: door, wall: ammo gone
        assert_eq!(p.at, 0);
        assert_eq!(p.chosen().unwrap().test, "door");
        // typing keeps the choice too
        p.step(1);
        p.typed('w');
        assert_eq!(p.chosen().unwrap().test, "wall");
    }

    #[test]
    fn lines_fit_the_rows_and_mark_the_choice() {
        let mut p = sample();
        p.cycle(1);
        p.typed('o');
        let l = p.lines(5);
        assert_eq!(l[0].text, "Filter: Failed   2 cards   search: o");
        assert_eq!(l.len(), 3);
        assert_eq!(l[1].text, "> smoke/door  Open the door");
        assert_eq!(l[2].text, "  hud/ammo  Ammo count");
        let mut p = sample();
        assert_eq!(p.lines(2).len(), 3);
        p.step(3);
        let l = p.lines(2);
        assert_eq!(l.len(), 3);
        assert!(l[2].text.starts_with("> hud/map"));
        assert!(l[1].text.starts_with("  hud/ammo"));
        assert_eq!(p.lines(0).len(), 1);
    }

    fn many(n: usize) -> Picker {
        Picker::new((0..n).map(|i| item("l", &format!("t{i}"), "Title", "rm05", false, false, false)).collect(), "rm05")
    }

    #[test]
    fn the_list_scrolls_only_when_the_choice_leaves_it() {
        let mut p = many(10);
        let row_of = |p: &Picker| {
            let l = p.lines(3);
            (l[1..].iter().position(|c| c.text.starts_with('>')).unwrap(), l[1].text.clone())
        };
        for want in [0, 1, 2, 2, 2] {
            assert_eq!(row_of(&p).0, want);
            p.step(1);
        }
        // at 5: the window is t3..t5 and the choice is on its last row
        assert_eq!(row_of(&p), (2, "  l/t3  Title".to_string()));
        p.step(-1);
        assert_eq!(row_of(&p), (1, "  l/t3  Title".to_string()), "going back moves the choice up the window");
        p.step(-1);
        assert_eq!(row_of(&p), (0, "> l/t3  Title".to_string()));
        p.step(-1);
        assert_eq!(row_of(&p), (0, "> l/t2  Title".to_string()), "it scrolls when the choice leaves the top");
        // fewer cards after a filter: the window comes back to the cards there are
        p.search = "t9".into();
        p.at = 0;
        let l = p.lines(3);
        assert_eq!((l.len(), l[1].text.as_str()), (2, "> l/t9  Title"));
    }

    #[test]
    fn chosen_is_the_row_that_is_drawn() {
        let mut p = sample();
        p.at = 99;
        assert_eq!(p.chosen().unwrap().test, "map");
        let l = p.lines(5);
        assert!(l.last().unwrap().text.starts_with("> hud/map"));
        p.search = "nothing".into();
        assert!(p.chosen().is_none());
    }
}
