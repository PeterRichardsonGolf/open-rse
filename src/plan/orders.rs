//! The launcher's plan data: each team's chain of points, every point with an id that stays with
//! it and the orders given there. A plan file's lines read into these, and a plan whose orders are
//! a plan file can say writes back through `write::plan_text` (`plain_plan`). Orders the plan file has
//! no words for are kept beside it (see `orders_file`).

use super::steps::{Grenade, RoeMode, RoeSpeed};
use super::write::{self, Action};
use super::{edit, Plan, Team};

type V3 = [f32; 3];

/// A number that stays with a point when others are added, moved or deleted
pub type PointId = u32;

/// What starts an order, and what ends a post
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trigger {
    Now,
    /// Never by itself: the player's own order sends the team on
    Never,
    /// A go code 0..3 (Alpha..Delta)
    GoCode(u8),
    Seconds(u16),
    /// Another team reaches a point (`order` none) or has done that order of it, then the delay
    After { team: u32, point: PointId, order: Option<u8>, delay: u16 },
    /// Nobody in the team has seen or heard a terrorist for this long
    Clear { seconds: u16 },
    /// A numbered meeting point, 1 to 9
    Meet(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Flashbang,
    Frag,
    Breach,
    ClearRoom,
    Snipe,
    Cover,
    Defend,
    /// A mission action on the object the target names
    Object,
    /// Wait at the point for the start trigger, then go on
    Wait,
    Look,
    OpenDoor,
    ShootLock,
    Search,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// The doorway by the point, where the order needs one
    None,
    Door(V3),
    Spot(V3),
    Object(String),
}

/// Who carries an order out
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Team,
    /// One place in the team, from 0
    Place(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    pub what: What,
    pub target: Target,
    pub start: Trigger,
    /// When a post ends; other orders have none
    pub end: Option<Trigger>,
    pub who: Who,
}

/// An order of a point
#[derive(Clone, Debug, PartialEq)]
pub enum Kept {
    Known(Order),
    /// An order of a newer version: kept as written, skipped in play; `must` when the plan makes
    /// no sense without it
    Unknown { raw: String, must: bool },
}

/// What a plan file's line says of a point: its action, where it looks and its go code
pub type Words = (Action, V3, i32);

#[derive(Clone, Debug, PartialEq)]
pub struct PlanPoint {
    /// 0 for a route point, which nothing names, and until the plan numbers it (`PlanDoc::number`)
    pub id: PointId,
    pub at: V3,
    /// A route point between two placed points
    pub route: bool,
    pub mode: RoeMode,
    pub speed: RoeSpeed,
    pub orders: Vec<Kept>,
}

/// An order whose point the plan no longer has
#[derive(Clone, Debug, PartialEq)]
pub struct Lost {
    pub team: u32,
    pub at: V3,
    pub order: Kept,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub team: u32,
    pub points: Vec<PlanPoint>,
}

/// A plan as the launcher's planning page holds it
#[derive(Clone, Debug, PartialEq)]
pub struct PlanDoc {
    /// The plan file as read: the map, the men, and the lines of the teams not edited
    pub base: Plan,
    pub routes: Vec<Route>,
    pub lost: Vec<Lost>,
    /// The id the next new point takes
    pub next: PointId,
    /// Lines of the plan file the chains could not hold; an edit of their team drops them
    pub odd: usize,
}

/// What the data alone shows to be wrong
#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    /// These points' waits go round in a circle, each (team, point)
    Circle(Vec<(u32, PointId)>),
    /// A trigger naming a team, point or order that is not there
    Missing { team: u32, point: PointId, named_team: u32, named_point: PointId },
}

impl Order {
    /// The nearest words a plan file has for this order; none when it has none
    pub fn words(&self) -> Option<Words> {
        let code = |t: Option<Trigger>| match t {
            Some(Trigger::GoCode(c)) => i32::from(c),
            _ => -1,
        };
        let (start, end) = (code(Some(self.start)), code(self.end));
        // A throw at a spot has no words: the file's throws go through the doorway by the point
        let (aim, spot) = match self.target {
            Target::Spot(p) => (p, true),
            _ => ([0.0; 3], false),
        };
        Some(match self.what {
            What::Flashbang if !spot => (Action::Grenade(Grenade::Flashbang), aim, start),
            What::Frag if !spot => (Action::Grenade(Grenade::FragGrenade), aim, start),
            What::Breach if !spot => (Action::BreachDoor, aim, start),
            What::Snipe if spot => (Action::Snipe, aim, end),
            What::Cover if spot => (Action::Cover, aim, end),
            What::Defend => (Action::Defend, aim, end),
            What::Object => match &self.target {
                Target::Object(name) => (Action::Object(name.clone(), 0), aim, start),
                _ => return None,
            },
            What::Wait if start >= 0 => (Action::Go, aim, start),
            _ => return None,
        })
    }

    /// Whether the plan file says all of this order
    pub fn is_original(&self) -> bool {
        let now = self.start == Trigger::Now;
        let coded = matches!(self.start, Trigger::GoCode(_));
        let released = matches!(self.end, Some(Trigger::Now | Trigger::GoCode(_)));
        let bare = self.target == Target::None;
        self.who == Who::Team && self.words().is_some() && match self.what {
            What::Flashbang | What::Frag | What::Breach => bare && (now || coded) && self.end.is_none(),
            What::Snipe | What::Cover => now && released,
            What::Defend => bare && now && released,
            What::Object => (now || coded) && self.end.is_none(),
            What::Wait => bare && coded && self.end.is_none(),
            _ => false,
        }
    }
}

impl PlanPoint {
    /// The point as the plan file has it, or the nearest to it
    pub fn plain(&self) -> write::Point {
        let words: Vec<Words> = self.orders.iter().filter_map(|k| match k {
            Kept::Known(o) => o.words(),
            Kept::Unknown { .. } => None,
        }).collect();
        let wait = words.iter().find(|w| w.0 == Action::Go).map_or(-1, |w| w.2);
        let mut p = write::Point { route: self.route, code: wait, ..write::Point::go(self.at, self.mode, self.speed) };
        if let Some((action, aim, code)) = words.into_iter().find(|w| w.0 != Action::Go) {
            // A wait before the action holds its release, when it names none of its own
            if code >= 0 {
                p.code = code;
            }
            if matches!(action, Action::Snipe | Action::Cover) {
                p.aim = aim;
            }
            p.action = action;
        }
        p
    }

    /// How many of the point's orders a plan file's line does not show
    pub fn hidden_orders(&self) -> usize {
        // A line says one order: the first it has words for, and it shows it all only when that is original
        let shown = self.orders.iter().find_map(|k| match k {
            Kept::Known(o) if o.words().is_some() => Some(o.is_original()),
            _ => None,
        });
        self.orders.len() - usize::from(shown == Some(true))
    }

    pub fn from_plain(p: &write::Point, id: PointId) -> PlanPoint {
        let code = u8::try_from(p.code).ok().map(Trigger::GoCode);
        let start = code.unwrap_or(Trigger::Now);
        let order = |what, target, start, end| Some(Order { what, target, start, end, who: Who::Team });
        // A post is taken at once and left on its go code; an action waits for its go code
        let post = |what, target| order(what, target, Trigger::Now, Some(start));
        let act = |what, target| order(what, target, start, None);
        let order = match &p.action {
            Action::Go => code.and_then(|_| act(What::Wait, Target::None)),
            Action::Grenade(Grenade::Flashbang) => act(What::Flashbang, Target::None),
            Action::Grenade(Grenade::FragGrenade) => act(What::Frag, Target::None),
            Action::BreachDoor => act(What::Breach, Target::None),
            Action::Snipe => post(What::Snipe, Target::Spot(p.aim)),
            Action::Cover => post(What::Cover, Target::Spot(p.aim)),
            Action::Defend => post(What::Defend, Target::None),
            Action::Object(name, _) => act(What::Object, Target::Object(name.clone())),
        };
        PlanPoint { id, at: p.at, route: p.route, mode: p.mode, speed: p.speed, orders: order.into_iter().map(Kept::Known).collect() }
    }
}

impl PlanDoc {
    pub fn from_plan(plan: Plan) -> PlanDoc {
        let mut doc = PlanDoc { base: Plan::default(), routes: Vec::new(), lost: Vec::new(), next: 1, odd: 0 };
        for t in &plan.teams {
            let (points, odd) = write::points_of_steps(&t.orders);
            doc.odd += odd;
            doc.routes.push(Route { team: t.number, points: points.iter().map(|p| PlanPoint::from_plain(p, 0)).collect() });
        }
        doc.base = plan;
        doc.number();
        doc
    }

    /// The plan file's plan: the teams not changed keep their own lines
    pub fn plain_plan(&self) -> Plan {
        let mut plan = self.base.clone();
        for route in &self.routes {
            let points: Vec<write::Point> = route.points.iter().map(PlanPoint::plain).collect();
            let lines = write::plan_lines(&points);
            match plan.teams.iter_mut().find(|t| t.number == route.team) {
                // The lines say the same: the file's own stay, however they are written
                Some(t) if write::plan_lines(&edit::chain(t)) == lines => {}
                Some(t) => edit::store(t, &points),
                None => {
                    let mut t = Team { number: route.team, ..Team::default() };
                    edit::store(&mut t, &points);
                    plan.teams.push(t);
                }
            }
        }
        plan
    }

    /// Whether the plan says more than a plan file can
    pub fn needs_orders_file(&self) -> bool {
        !self.lost.is_empty() || self.routes.iter().flat_map(|r| &r.points).any(|p| match p.orders.as_slice() {
            [] => false,
            [Kept::Known(o)] => !o.is_original(),
            _ => true,
        })
    }

    pub fn route(&self, team: u32) -> Option<&[PlanPoint]> {
        self.routes.iter().find(|r| r.team == team).map(|r| r.points.as_slice())
    }

    /// Change a team's chain (the team is added when the plan has none of that number), then
    /// number its new points
    pub fn edit<T>(&mut self, team: u32, change: impl FnOnce(&mut Vec<PlanPoint>) -> T) -> T {
        let k = self.routes.iter().position(|r| r.team == team).unwrap_or_else(|| {
            self.routes.push(Route { team, points: Vec::new() });
            self.routes.len() - 1
        });
        let out = change(&mut self.routes[k].points);
        self.number();
        out
    }

    /// Give every placed point without an id the next one
    pub fn number(&mut self) {
        for p in self.routes.iter_mut().flat_map(|r| &mut r.points) {
            if p.id == 0 && !p.route {
                p.id = self.next;
                self.next += 1;
            }
        }
    }

    pub fn checks(&self) -> Vec<Check> {
        checks::of(self)
    }
}

/// The checks that need only the data
mod checks {
    use super::*;

    fn triggers(k: &Kept) -> impl Iterator<Item = Trigger> {
        let t = match k {
            Kept::Known(o) => [Some(o.start), o.end],
            Kept::Unknown { .. } => [None, None],
        };
        t.into_iter().flatten()
    }

    pub(super) fn of(doc: &PlanDoc) -> Vec<Check> {
        // One node for arriving at each point and one for each of its orders done; an edge to
        // each node that must be reached first
        let mut first = Vec::new();
        let mut owner: Vec<(usize, usize)> = Vec::new();
        for (r, route) in doc.routes.iter().enumerate() {
            let mut of_route = Vec::new();
            for (p, point) in route.points.iter().enumerate() {
                of_route.push(owner.len());
                owner.extend(std::iter::repeat_n((r, p), point.orders.len() + 1));
            }
            first.push(of_route);
        }
        // Each team's meeting points in the order it comes to them, as (number, which one of that
        // number, point): the k-th of a number meets the other teams' k-th
        let meets: Vec<Vec<(u8, usize, usize)>> = doc.routes.iter().map(|route| {
            let mut out: Vec<(u8, usize, usize)> = Vec::new();
            for (p, point) in route.points.iter().enumerate() {
                for t in point.orders.iter().flat_map(triggers) {
                    if let Trigger::Meet(n) = t {
                        let nth = out.iter().filter(|m| m.0 == n).count();
                        out.push((n, nth, p));
                    }
                }
            }
            out
        }).collect();
        let mut found = Vec::new();
        let mut needs: Vec<Vec<usize>> = vec![Vec::new(); owner.len()];
        for (r, route) in doc.routes.iter().enumerate() {
            for (p, point) in route.points.iter().enumerate() {
                let arrive = first[r][p];
                if p > 0 {
                    needs[arrive].push(first[r][p - 1] + route.points[p - 1].orders.len());
                }
                for (k, order) in point.orders.iter().enumerate() {
                    let done = arrive + k + 1;
                    needs[done].push(done - 1);
                    for t in triggers(order) {
                        match t {
                            Trigger::After { team, point: named, order: after, .. } => {
                                let there = doc.routes.iter().position(|x| x.team == team)
                                    .and_then(|x| Some((x, doc.routes[x].points.iter().position(|q| q.id == named)?)));
                                match there {
                                    Some((x, q)) if after.is_none_or(|a| usize::from(a) < doc.routes[x].points[q].orders.len()) => {
                                        needs[done].push(first[x][q] + after.map_or(0, |a| usize::from(a) + 1));
                                    }
                                    _ => found.push(Check::Missing { team: route.team, point: point.id, named_team: team, named_point: named }),
                                }
                            }
                            Trigger::Meet(n) => {
                                let Some(&(_, nth, _)) = meets[r].iter().find(|m| m.0 == n && m.2 == p) else { continue };
                                for (x, others) in meets.iter().enumerate().filter(|&(x, _)| x != r) {
                                    if let Some(&(_, _, q)) = others.iter().find(|m| m.0 == n && m.1 == nth) {
                                        needs[done].push(first[x][q]);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        for circle in circles(&needs) {
            let mut at: Vec<(u32, PointId)> = circle.iter().map(|&n| {
                let (r, p) = owner[n];
                (doc.routes[r].team, doc.routes[r].points[p].id)
            }).collect();
            at.sort_unstable();
            at.dedup();
            found.push(Check::Circle(at));
        }
        found
    }

    /// The groups of nodes that each need themselves (Tarjan's strongly connected components,
    /// without recursion: a route may have hundreds of points)
    fn circles(needs: &[Vec<usize>]) -> Vec<Vec<usize>> {
        const NEW: usize = usize::MAX;
        let n = needs.len();
        let (mut index, mut low, mut on) = (vec![NEW; n], vec![0; n], vec![false; n]);
        let (mut stack, mut out, mut next) = (Vec::new(), Vec::new(), 0);
        for root in 0..n {
            if index[root] != NEW {
                continue;
            }
            let mut walk = vec![(root, 0)];
            while let Some(&(v, edge)) = walk.last() {
                if edge == 0 && index[v] == NEW {
                    index[v] = next;
                    low[v] = next;
                    next += 1;
                    stack.push(v);
                    on[v] = true;
                }
                if let Some(&w) = needs[v].get(edge) {
                    let top = walk.len() - 1;
                    walk[top].1 += 1;
                    if index[w] == NEW {
                        walk.push((w, 0));
                    } else if on[w] {
                        low[v] = low[v].min(index[w]);
                    }
                    continue;
                }
                walk.pop();
                if let Some(&(u, _)) = walk.last() {
                    low[u] = low[u].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut group = Vec::new();
                    while let Some(w) = stack.pop() {
                        on[w] = false;
                        group.push(w);
                        if w == v {
                            break;
                        }
                    }
                    if group.len() > 1 || needs[v].contains(&v) {
                        out.push(group);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn plan(teams: &[(u32, &str)]) -> Plan {
        let teams = teams.iter().map(|&(number, text)| {
            let steps: Vec<String> = text.lines().map(str::to_string).collect();
            let orders = steps.iter().map(|l| crate::plan::steps::parse_step(l)).collect();
            Team { number, starts: vec![([0.0; 3], 0)], steps, orders, has_plan: true }
        }).collect();
        Plan { map: "a.map".into(), dir: "a".into(), mission: "A.MIS".into(), members: Vec::new(), teams }
    }

    /// Every plan file under data/
    pub(crate) fn installed() -> Vec<std::path::PathBuf> {
        let (mut found, mut dirs) = (Vec::new(), vec![std::path::PathBuf::from("data")]);
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pln")) {
                    found.push(p);
                }
            }
        }
        found
    }

    pub(crate) fn order(what: What, target: Target, start: Trigger, end: Option<Trigger>) -> Order {
        Order { what, target, start, end, who: Who::Team }
    }

    pub(crate) const ALL: &str = "ROE Engage\nROE Normal\nMoveTo 1 0 0 0\nMoveTo 2 0 0 1\nGrenadeRoom Flashbang -1 3 0 0\nBreachDoor 4 0 0 0\nSnipe 9 0 9 5 0 0 1\nCover 8 0 8  6 0 0 -1\nDefend 7 0 0  2\nMoveTo 8 0 0 0\nWaitFor 3\nMoveTo 9 0 0 0\nWaitFor -1\nManipulateObject \"bomb1\"";

    #[test]
    fn a_plan_files_lines_read_into_points_with_ids_and_orders() {
        let doc = PlanDoc::from_plan(plan(&[(1, ALL), (2, "ROE Recon\nROE Blitz\nMoveTo 1 1 1 0")]));
        let r = doc.route(1).unwrap();
        assert_eq!(r.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 0, 2, 3, 4, 5, 6, 7, 8], "route points are not numbered");
        assert_eq!(doc.route(2).unwrap()[0].id, 9);
        assert_eq!(doc.next, 10);
        assert!(r[0].orders.is_empty() && r[1].route);
        let code = |c| Trigger::GoCode(c);
        let want = [
            order(What::Flashbang, Target::None, Trigger::Now, None),
            order(What::Breach, Target::None, code(0), None),
            order(What::Snipe, Target::Spot([9.0, 0.0, 9.0]), Trigger::Now, Some(code(1))),
            order(What::Cover, Target::Spot([8.0, 0.0, 8.0]), Trigger::Now, Some(Trigger::Now)),
            order(What::Defend, Target::None, Trigger::Now, Some(code(2))),
            order(What::Wait, Target::None, code(3), None),
            order(What::Object, Target::Object("bomb1".into()), Trigger::Now, None),
        ];
        for (p, w) in r[2..].iter().zip(want) {
            assert_eq!(p.orders, [Kept::Known(w.clone())]);
            assert!(w.is_original(), "{w:?}");
        }
        assert!(!doc.needs_orders_file());
        assert_eq!(doc.odd, 0);
    }

    #[test]
    fn a_team_not_changed_keeps_its_own_lines_and_a_changed_one_is_written_anew() {
        // A hand-written plan: odd spacing and a line no chain holds
        let base = plan(&[(1, "ROE Engage\nMoveTo  1 0 0 0\nDance"), (2, "ROE Engage\nROE Normal\nMoveTo 1 1 1 0")]);
        let mut doc = PlanDoc::from_plan(base.clone());
        assert_eq!(doc.plain_plan(), base);
        assert_eq!(doc.odd, 1);
        doc.edit(2, |pts| pts[0].speed = RoeSpeed::Blitz);
        let out = doc.plain_plan();
        assert_eq!(out.teams[0], base.teams[0]);
        assert_eq!(out.teams[1].steps, ["ROE Engage", "ROE Blitz", "MoveTo 1 1 1 0"]);
    }

    #[test]
    fn every_installed_plan_is_written_back_byte_for_byte() {
        let files = installed();
        if files.is_empty() {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and data/ holds no plan");
            println!("SKIPPED: no plans under data");
            return;
        }
        let (mut read, mut rebuilt, mut teams) = (0, 0, 0);
        for path in &files {
            let Ok(plan) = crate::plan::read(path) else { continue };
            read += 1;
            let doc = PlanDoc::from_plan(plan.clone());
            assert!(!doc.needs_orders_file(), "{}", path.display());
            assert_eq!(write::bytes(&doc.plain_plan()), write::bytes(&plan), "{}", path.display());
            // The chains alone, without the kept lines, say the same
            for (t, r) in plan.teams.iter().zip(&doc.routes) {
                let pts: Vec<write::Point> = r.points.iter().map(PlanPoint::plain).collect();
                assert_eq!(write::plan_lines(&pts), write::plan_lines(&edit::chain(t)), "{} team {}", path.display(), t.number);
                teams += 1;
                rebuilt += usize::from(!pts.is_empty());
            }
        }
        println!("plan files: {read} of {} read and written back the same; {rebuilt} of {teams} teams have a chain", files.len());
        assert!(read > 0);
    }

    #[test]
    fn a_new_order_is_written_as_the_nearest_plain_point() {
        let t = |s| Trigger::Seconds(s);
        let spot = [5.0, 0.0, 5.0];
        let plain = |orders: Vec<Order>| {
            let p = PlanPoint { id: 1, at: [1.0, 0.0, 0.0], route: false, mode: RoeMode::Engage, speed: RoeSpeed::Normal, orders: orders.into_iter().map(Kept::Known).collect() };
            write::plan_lines(&[p.plain()])[2..].join("\n")
        };
        assert_eq!(plain(vec![order(What::Frag, Target::Spot(spot), Trigger::Now, None)]), "MoveTo 1 0 0 0");
        assert_eq!(plain(vec![order(What::Search, Target::None, Trigger::Now, Some(t(9)))]), "MoveTo 1 0 0 0");
        assert_eq!(plain(vec![order(What::Wait, Target::None, t(9), None)]), "MoveTo 1 0 0 0");
        assert_eq!(plain(vec![order(What::Snipe, Target::Spot(spot), Trigger::Now, Some(t(20)))]), "Snipe 5 0 5 1 0 0 -1");
        assert_eq!(plain(vec![order(What::Defend, Target::None, Trigger::Now, Some(Trigger::Never))]), "Defend 1 0 0  -1");
        // A door the planner chose is the doorway the game finds
        assert_eq!(plain(vec![order(What::Breach, Target::Door(spot), Trigger::Now, None)]), "BreachDoor 1 0 0 -1");
        // The first order with words is the point's; a wait before it lends its go code
        let wait = order(What::Wait, Target::None, Trigger::GoCode(1), None);
        let throw = order(What::Flashbang, Target::None, Trigger::Now, None);
        let room = order(What::ClearRoom, Target::None, Trigger::Now, None);
        assert_eq!(plain(vec![room.clone(), wait.clone(), throw]), "GrenadeRoom Flashbang 1 1 0 0");
        assert_eq!(plain(vec![wait.clone(), room.clone()]), "MoveTo 1 0 0 0\nWaitFor 1");
        for o in [room, order(What::Frag, Target::Spot(spot), Trigger::Now, None), order(What::Breach, Target::Door(spot), Trigger::Now, None)] {
            assert!(!o.is_original(), "{o:?}");
        }
        let mut one_man = wait;
        one_man.who = Who::Place(1);
        assert!(!one_man.is_original());
    }

    #[test]
    fn a_plan_needs_the_orders_file_only_for_what_a_plan_file_cannot_say() {
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nBreachDoor 2 0 0 -1")]));
        assert!(!doc.needs_orders_file());
        // Two orders at one point, each one a plan file can say
        doc.edit(1, |p| p[1].orders.push(Kept::Known(order(What::Flashbang, Target::None, Trigger::Now, None))));
        assert!(doc.needs_orders_file());
        doc.edit(1, |p| p[1].orders = vec![Kept::Unknown { raw: "{}".into(), must: false }]);
        assert!(doc.needs_orders_file());
        doc.edit(1, |p| p[1].orders.clear());
        assert!(!doc.needs_orders_file());
        doc.lost.push(Lost { team: 1, at: [0.0; 3], order: Kept::Unknown { raw: "{}".into(), must: false } });
        assert!(doc.needs_orders_file());
    }

    /// A doc of two teams with three points each: ids 1,2,3 and 4,5,6
    fn two() -> PlanDoc {
        let t = "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nMoveTo 3 0 0 0";
        PlanDoc::from_plan(plan(&[(1, t), (2, t)]))
    }

    fn wait(doc: &mut PlanDoc, team: u32, k: usize, start: Trigger) {
        doc.edit(team, |p| p[k].orders.push(Kept::Known(order(What::Wait, Target::None, start, None))));
    }

    fn after(team: u32, point: PointId) -> Trigger {
        Trigger::After { team, point, order: None, delay: 0 }
    }

    #[test]
    fn waits_that_go_round_in_a_circle_are_found() {
        let mut doc = two();
        wait(&mut doc, 1, 1, after(2, 6));
        assert_eq!(doc.checks(), []);
        // Team 2 waits at its second point for team 1's third, which team 1 reaches only after its own wait
        wait(&mut doc, 2, 1, after(1, 3));
        let got = doc.checks();
        let [Check::Circle(at)] = got.as_slice() else { panic!("{got:?}") };
        assert!(at.contains(&(1, 2)) && at.contains(&(2, 5)), "{at:?}");
        // Each waits only for the other to arrive: both arrive, both go on
        let mut doc = two();
        wait(&mut doc, 1, 1, after(2, 5));
        wait(&mut doc, 2, 1, after(1, 2));
        assert_eq!(doc.checks(), []);
        // For each other's order to be done: a circle
        let mut doc = two();
        wait(&mut doc, 1, 1, Trigger::After { team: 2, point: 5, order: Some(0), delay: 3 });
        wait(&mut doc, 2, 1, Trigger::After { team: 1, point: 2, order: Some(0), delay: 0 });
        assert!(matches!(doc.checks().as_slice(), [Check::Circle(_)]));
        // A post's end counts as a wait
        let mut doc = two();
        let done = Trigger::After { team: 2, point: 4, order: Some(0), delay: 0 };
        doc.edit(1, |p| p[0].orders.push(Kept::Known(order(What::Defend, Target::None, Trigger::Now, Some(done)))));
        wait(&mut doc, 2, 0, after(1, 2));
        assert!(matches!(doc.checks().as_slice(), [Check::Circle(_)]));
    }

    #[test]
    fn meeting_points_release_each_other_unless_they_are_crossed() {
        let mut doc = two();
        wait(&mut doc, 1, 1, Trigger::Meet(1));
        wait(&mut doc, 2, 2, Trigger::Meet(1));
        assert_eq!(doc.checks(), []);
        // 1 then 2 for one team, 2 then 1 for the other: neither arrives
        let mut doc = two();
        wait(&mut doc, 1, 0, Trigger::Meet(1));
        wait(&mut doc, 1, 1, Trigger::Meet(2));
        wait(&mut doc, 2, 0, Trigger::Meet(2));
        wait(&mut doc, 2, 1, Trigger::Meet(1));
        assert!(matches!(doc.checks().as_slice(), [Check::Circle(_)]));
    }

    #[test]
    fn a_trigger_naming_what_is_not_there_is_found() {
        let mut doc = two();
        wait(&mut doc, 1, 0, after(3, 4));
        wait(&mut doc, 1, 1, after(2, 99));
        wait(&mut doc, 1, 2, Trigger::After { team: 2, point: 4, order: Some(2), delay: 0 });
        let missing = |point, named_team, named_point| Check::Missing { team: 1, point, named_team, named_point };
        assert_eq!(doc.checks(), [missing(1, 3, 4), missing(2, 2, 99), missing(3, 2, 4)]);
    }

    #[test]
    fn a_long_route_is_checked_without_running_out_of_stack() {
        let lines: String = (0..2000).map(|i| format!("MoveTo {i} 0 0 0\n")).collect();
        let doc = PlanDoc::from_plan(plan(&[(1, &lines)]));
        assert_eq!(doc.checks(), []);
    }

    #[test]
    fn a_grenade_of_each_kind_keeps_its_kind() {
        let doc = PlanDoc::from_plan(plan(&[(1, "GrenadeRoom FragGrenade 2 1 0 0")]));
        let p = &doc.route(1).unwrap()[0];
        assert_eq!(p.plain().action, Action::Grenade(Grenade::FragGrenade));
        assert_eq!(p.plain().code, 2);
    }
}
