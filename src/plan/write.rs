//! A team's plan as the planning screen holds it (a chain of points the player placed and the
//! route points between them) and the plan lines the game writes from it, as the original's
//! planner writes them: the team's start is its first point; the plan opens with the first
//! point's mode and speed; each point then gives its step; after each placed point (not a route
//! point) a changed mode, a changed speed, and its go code when it has one and no action.
//! `points_of` reads a plan's lines back into points, so a plan file can be loaded, changed and
//! saved again.

use super::steps::{parse_step, Grenade, RoeMode, RoeSpeed, Step};

type V3 = [f32; 3];

/// What a placed point does, by the planning screen's action buttons
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Go there (no action)
    Go,
    /// Throw a flashbang or a frag grenade into the room by the point
    Grenade(Grenade),
    BreachDoor,
    /// Shoot from the point at the aim point
    Snipe,
    /// Stand at the point covering the aim point
    Cover,
    Defend,
    /// Work the mission object by its name (place a bug, disarm a bomb...): the name, and the
    /// number of the button pressed for it (7..13), 0 for a point read from a file
    Object(String, u8),
}

/// One point of a team's chain
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub at: V3,
    /// A route point the planner put between two placed points; placed points are false
    pub route: bool,
    pub mode: RoeMode,
    pub speed: RoeSpeed,
    pub action: Action,
    /// Where a Snipe or a Cover point looks
    pub aim: V3,
    /// The go code 0..3 (Alpha..Delta), -1 for none
    pub code: i32,
}

impl Point {
    /// A placed point that only goes there, in the given mode and speed
    pub fn go(at: V3, mode: RoeMode, speed: RoeSpeed) -> Point {
        Point { at, route: false, mode, speed, action: Action::Go, aim: at, code: -1 }
    }
}

/// A number as the plan files write it: six significant digits, no trailing zeros (C's `%g`)
pub fn number(v: f32) -> String {
    let v = v as f64;
    if v == 0.0 {
        return "0".into();
    }
    let exp = v.abs().log10().floor() as i32;
    if !(-5..6).contains(&exp) {
        let s = format!("{:.5e}", v);
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = trim_zeros(m);
        let e: i32 = e.parse().unwrap_or(0);
        return format!("{m}e{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    }
    let decimals = (5 - exp).max(0) as usize;
    trim_zeros(&format!("{:.*}", decimals, v)).to_string()
}

fn trim_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

fn point(p: V3) -> String {
    format!("{} {} {}", number(p[0]), number(p[1]), number(p[2]))
}

fn mode_word(m: RoeMode) -> &'static str {
    match m {
        RoeMode::Engage => "Engage",
        RoeMode::SilentEngage => "SilentEngage",
        RoeMode::Recon => "Recon",
        RoeMode::Escort => "Escort",
    }
}

fn speed_word(s: RoeSpeed) -> &'static str {
    match s {
        RoeSpeed::Cautious => "Cautious",
        RoeSpeed::Normal => "Normal",
        RoeSpeed::Blitz => "Blitz",
    }
}

/// The plan lines (between `BeginPlan` and `EndPlan`) of a team's chain; none for an empty chain
pub fn plan_lines(points: &[Point]) -> Vec<String> {
    let Some(first) = points.first() else { return Vec::new() };
    let mut out = vec![format!("ROE {}", mode_word(first.mode)), format!("ROE {}", speed_word(first.speed))];
    let (mut mode, mut speed) = (first.mode, first.speed);
    for p in points {
        let k = p.route as i32;
        match &p.action {
            Action::Go => out.push(format!("MoveTo {} {k}", point(p.at))),
            Action::Grenade(g) => {
                let name = match g {
                    Grenade::Flashbang => "Flashbang",
                    Grenade::FragGrenade => "FragGrenade",
                };
                out.push(format!("GrenadeRoom {name} {} {}", p.code, point(p.at)));
            }
            Action::BreachDoor => out.push(format!("BreachDoor {} {}", point(p.at), p.code)),
            Action::Snipe => out.push(format!("Snipe {} {} {}", point(p.aim), point(p.at), p.code)),
            Action::Cover => out.push(format!("Cover {}  {} {}", point(p.aim), point(p.at), p.code)),
            Action::Defend => out.push(format!("Defend {}  {}", point(p.at), p.code)),
            Action::Object(name, _) => {
                out.push(format!("MoveTo {} {k}", point(p.at)));
                out.push(format!("WaitFor {}", p.code));
                out.push(format!("ManipulateObject \"{name}\""));
            }
        }
        if !p.route {
            if p.mode != mode {
                out.push(format!("ROE {}", mode_word(p.mode)));
                mode = p.mode;
            }
            if p.speed != speed {
                out.push(format!("ROE {}", speed_word(p.speed)));
                speed = p.speed;
            }
            if p.code != -1 && p.action == Action::Go {
                out.push(format!("WaitFor {}", p.code));
            }
        }
    }
    out
}

/// A team's block of a plan file: its number, its one start (the chain's first point), and its plan
pub fn team_block(number: u32, points: &[Point]) -> String {
    let mut s = format!("{number}\n");
    match points.first() {
        Some(first) => s += &format!("1\n{} 0\n", point(first.at)),
        None => s += "0\n",
    }
    s += "BeginPlan\n";
    for line in plan_lines(points) {
        s += &line;
        s += "\n";
    }
    s += "EndPlan\n";
    s
}

/// The whole plan file as the original's planner writes it: the map, its folder and the mission,
/// each member with their kit, the mission again, then each team's starts and its plan
pub fn plan_text(plan: &super::Plan) -> String {
    let mut s = format!("{}\n{}\n{}\n{}\n", plan.map, plan.dir, plan.mission, plan.members.len());
    for m in &plan.members {
        let role = if m.avatar { "avatar" } else { "ai" };
        // An empty field is quoted: a bare one is no field when the file is read back
        let face = if m.face.is_empty() { "\"\"" } else { m.face.as_str() };
        s += &format!("\"{}\" \"{}\" \"{}\" {} {} {} {role} {} {}", m.id, m.name, m.designation, m.rating, face, m.actor, m.team, m.slot);
        for t in &m.tail {
            s += &format!(" {t}");
        }
        s += " \n";
        s += &format!("\"{}\"\n\"{}\"\n", m.kind, m.kit);
        for l in &m.head_lines {
            s += &format!("\"{l}\"\n");
        }
        for (i, w) in m.weapons.iter().enumerate() {
            let label = m.labels.get(i).map_or(if i == 0 { "Primary+" } else { "Secondary+" }, |l| l.as_str());
            let ammo = m.ammo.get(i).filter(|a| !a.is_empty()).map(|a| format!("\t\t\"{a}\"")).unwrap_or_default();
            s += &format!("\"{label}\"\t\t\"{w}\"\t\t{}{ammo}\n", m.magazines.get(i).copied().unwrap_or(0));
        }
        s += &format!("\"{}\"\n{}\n", m.uniform, m.models.len());
        for model in &m.models {
            s += &format!("\"{model}\"\n");
        }
        s += &format!("{}\n", m.equipment.len());
        for (file, n) in &m.equipment {
            s += &format!("\"{file}\"\t\t{n}\n");
        }
        s += "\n";
    }
    s += &format!("\"{}\"\n\n{}\n", plan.mission, plan.teams.len());
    for t in &plan.teams {
        s += &format!("\n{}\n{}\n", t.number, t.starts.len());
        for (at, flag) in &t.starts {
            s += &format!("{} {flag}\n", point(*at));
        }
        if t.has_plan {
            s += "BeginPlan\n";
            for line in &t.steps {
                s += line;
                s += "\n";
            }
            s += "EndPlan\n";
        }
    }
    s
}

/// Where the milestone plan is kept under our user data folder: the plan the game starts from
pub fn milestone_in(root: &std::path::Path) -> std::path::PathBuf {
    root.join("plan").join("mileston.pln")
}

/// The plan file's bytes, in Latin-1
pub fn bytes(plan: &super::Plan) -> Vec<u8> {
    plan_text(plan).chars().map(|c| u8::try_from(c as u32).unwrap_or(b'?')).collect()
}

/// Write the plan to `path` (Latin-1, as the original's files are), making its folder
pub fn save(plan: &super::Plan, path: &std::path::Path) -> anyhow::Result<()> {
    let bytes = bytes(plan);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

fn last_placed(pts: &mut [Point]) -> Option<&mut Point> {
    pts.iter_mut().rev().find(|p| !p.route)
}

/// The chain a team's plan lines describe, read the way `plan_lines` writes them. Lines it cannot
/// place (a step the planner never writes, or one out of the planner's order) are counted in the
/// second value; the chain then still holds every point it could read.
pub fn points_of(lines: &[String]) -> (Vec<Point>, usize) {
    let steps: Vec<Step> = lines.iter().map(|l| parse_step(l)).collect();
    points_of_steps(&steps)
}

/// `points_of` for steps already typed
pub fn points_of_steps(steps: &[Step]) -> (Vec<Point>, usize) {
    let (pts, _, odd) = read_chain(steps);
    (pts, odd)
}

/// The same chain with the place in `steps` of each point's own line, in the second value
pub fn points_of_steps_at(steps: &[Step]) -> (Vec<Point>, Vec<usize>) {
    let (pts, at, _) = read_chain(steps);
    (pts, at)
}

fn read_chain(steps: &[Step]) -> (Vec<Point>, Vec<usize>, usize) {
    let mut mode = RoeMode::Engage;
    let mut speed = RoeSpeed::Normal;
    let mut pts: Vec<Point> = Vec::new();
    let mut odd = 0;
    let mut i = 0;
    let mut lines = Vec::new();
    // the opening mode and speed belong to the first point
    while let Some(s) = steps.get(i) {
        match s {
            Step::Mode(m) if pts.is_empty() => mode = *m,
            Step::Speed(v) if pts.is_empty() => speed = *v,
            _ => break,
        }
        i += 1;
    }
    while i < steps.len() {
        let base = move |at: V3| Point { at, route: false, mode, speed, action: Action::Go, aim: at, code: -1 };
        let (line, had) = (i, pts.len());
        match &steps[i] {
            Step::MoveTo { at, flag } => {
                if let (Some(Step::WaitFor { code }), Some(Step::ManipulateObject { name })) = (steps.get(i + 1), steps.get(i + 2)) {
                    pts.push(Point { action: Action::Object(name.clone(), 0), route: *flag != 0, code: *code, ..base(*at) });
                    i += 2;
                } else {
                    pts.push(Point { route: *flag != 0, ..base(*at) });
                }
            }
            Step::GrenadeRoom { grenade, n, at } => pts.push(Point { action: Action::Grenade(*grenade), code: *n, ..base(*at) }),
            Step::BreachDoor { at, n } => pts.push(Point { action: Action::BreachDoor, code: *n, ..base(*at) }),
            Step::Snipe { at, target, code } => pts.push(Point { action: Action::Snipe, aim: *target, code: *code, ..base(*at) }),
            Step::Cover { at, watch, code } => pts.push(Point { action: Action::Cover, aim: *watch, code: *code, ..base(*at) }),
            Step::Defend { at, code } => pts.push(Point { action: Action::Defend, code: *code, ..base(*at) }),
            // a change of mode or speed is set at the placed point before it and holds from there
            Step::Mode(m) => {
                mode = *m;
                match last_placed(&mut pts) {
                    Some(p) => p.mode = *m,
                    None => odd += 1,
                }
            }
            Step::Speed(v) => {
                speed = *v;
                match last_placed(&mut pts) {
                    Some(p) => p.speed = *v,
                    None => odd += 1,
                }
            }
            // a line on its own is the action of the point before it
            Step::ManipulateObject { name } => match pts.last_mut() {
                Some(p) if p.action == Action::Go => p.action = Action::Object(name.clone(), 0),
                _ => odd += 1,
            },
            Step::WaitFor { code } => match pts.last_mut() {
                Some(p) if !p.route && p.action == Action::Go && p.code == -1 => p.code = *code,
                _ => odd += 1,
            },
            _ => odd += 1,
        }
        if pts.len() > had {
            lines.push(line);
        }
        i += 1;
    }
    (pts, lines, odd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    // A bare empty field is no field when the file is read back: every one after it moves up, and the man joins another team
    #[test]
    fn a_member_with_no_picture_keeps_his_team_and_place() {
        let man = crate::plan::Member { id: "TeamMember13".into(), name: "Price, Edward".into(), designation: "[ No Designation ]".into(), rating: "66".into(), face: String::new(), actor: "Price.act".into(), team: 1, slot: 3, tail: vec!["0".into(), "0".into(), "0".into()], kind: "TEAM MEMBER".into(), ..Default::default() };
        let plan = crate::plan::Plan { map: "a.map".into(), dir: "a".into(), mission: "A.MIS".into(), members: vec![man], ..Default::default() };
        let back = crate::plan::parse(&plan_text(&plan)).unwrap();
        let m = &back.members[0];
        assert_eq!((m.team, m.slot, m.actor.as_str(), m.face.as_str(), m.avatar), (1, 3, "Price.act", "", false));
    }

    #[test]
    fn numbers_are_written_as_the_plan_files_write_them() {
        assert_eq!(number(24185.8), "24185.8");
        assert_eq!(number(34259.0), "34259");
        assert_eq!(number(32767.0), "32767");
        assert_eq!(number(-7.5), "-7.5");
        assert_eq!(number(0.0), "0");
        assert_eq!(number(123456.7), "123457");
    }

    #[test]
    fn a_chain_opens_with_its_first_mode_and_speed_and_marks_route_points() {
        let a = Point::go([1.0, 2.0, 3.0], RoeMode::Engage, RoeSpeed::Normal);
        let r = Point { route: true, ..Point::go([4.0, 2.0, 3.0], RoeMode::Engage, RoeSpeed::Normal) };
        let b = Point { code: 0, ..Point::go([5.0, 2.0, 3.0], RoeMode::Escort, RoeSpeed::Blitz) };
        assert_eq!(plan_lines(&[a, r, b]), lines("ROE Engage\nROE Normal\nMoveTo 1 2 3 0\nMoveTo 4 2 3 1\nMoveTo 5 2 3 0\nROE Escort\nROE Blitz\nWaitFor 0"));
    }

    #[test]
    fn actions_write_their_own_steps() {
        let at = [10.0, 20.0, 30.0];
        let p = |action, code| Point { action, code, aim: [1.0, 2.0, 3.0], ..Point::go(at, RoeMode::Engage, RoeSpeed::Normal) };
        let got = plan_lines(&[
            p(Action::Grenade(Grenade::Flashbang), -1),
            p(Action::BreachDoor, 0),
            p(Action::Snipe, 1),
            p(Action::Cover, 2),
            p(Action::Defend, 0),
            p(Action::Object("bomb1".into(), 7), 3),
        ]);
        assert_eq!(&got[2..], &lines("GrenadeRoom Flashbang -1 10 20 30\nBreachDoor 10 20 30 0\nSnipe 1 2 3 10 20 30 1\nCover 1 2 3  10 20 30 2\nDefend 10 20 30  0\nMoveTo 10 20 30 0\nWaitFor 3\nManipulateObject \"bomb1\"")[..]);
    }

    #[test]
    fn a_team_block_starts_on_its_first_point() {
        let a = Point::go([1.0, 2.0, 3.0], RoeMode::Recon, RoeSpeed::Cautious);
        assert_eq!(team_block(2, &[a]), "2\n1\n1 2 3 0\nBeginPlan\nROE Recon\nROE Cautious\nMoveTo 1 2 3 0\nEndPlan\n");
        assert_eq!(team_block(3, &[]), "3\n0\nBeginPlan\nEndPlan\n");
    }

    #[test]
    fn lines_read_back_into_the_same_chain() {
        let text = lines("ROE Engage\nROE Normal\nMoveTo 1 2 3 0\nMoveTo 4 2 3 1\nMoveTo 5 2 3 0\nROE Escort\nWaitFor 0\nCover 1 2 3  6 2 3 1\nMoveTo 7 2 3 0\nWaitFor -1\nManipulateObject \"phone\"");
        let (pts, odd) = points_of(&text);
        assert_eq!(odd, 0);
        assert_eq!(pts.len(), 5);
        assert!(pts[1].route);
        assert_eq!((pts[2].mode, pts[2].code), (RoeMode::Escort, 0));
        assert_eq!((pts[3].action.clone(), pts[3].aim), (Action::Cover, [1.0, 2.0, 3.0]));
        assert_eq!(pts[4].action, Action::Object("phone".into(), 0));
        assert_eq!(plan_lines(&pts), text);
    }

    #[test]
    fn a_manipulate_line_on_its_own_is_the_action_of_the_point_before_it() {
        let (pts, odd) = points_of(&lines("ROE Engage\nROE Normal\nMoveTo 1 2 3 0\nMoveTo 4 2 3 0\nManipulateObject \"phone\""));
        assert_eq!((pts.len(), odd), (2, 0));
        assert_eq!((&pts[0].action, &pts[1].action), (&Action::Go, &Action::Object("phone".into(), 0)));
        let out = plan_lines(&pts);
        assert!(out.contains(&"ManipulateObject \"phone\"".to_string()), "{out:?}");
        assert_eq!(points_of(&out).0, pts);
    }

    #[test]
    fn any_nonzero_move_flag_is_a_route_point() {
        let (pts, odd) = points_of(&lines("ROE Engage\nROE Normal\nMoveTo 1 2 3 0\nMoveTo 4 2 3 2\nMoveTo 5 2 3 -1\nMoveTo 6 2 3 2\nWaitFor 1\nManipulateObject \"phone\""));
        assert_eq!(odd, 0);
        assert_eq!(pts.iter().map(|p| p.route).collect::<Vec<_>>(), [false, true, true, true]);
        assert_eq!(pts[3].action, Action::Object("phone".into(), 0));
    }

    // Every plan the game ships, read into chains and written again, gives its own lines back,
    // except the plans whose lines the planner could not have written (hand-made), which are
    // counted. A change in either direction that breaks the planner's own plans shows here.
    #[test]
    fn the_shipped_plans_round_trip() {
        let dir = std::path::Path::new("data/plan");
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let (mut teams, mut same) = (0, 0);
        for e in entries.flatten() {
            let path = e.path();
            if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("pln")) {
                continue;
            }
            let Ok(plan) = super::super::read(&path) else { continue };
            for t in &plan.teams {
                if t.steps.is_empty() {
                    continue;
                }
                teams += 1;
                let (pts, odd) = points_of(&t.steps);
                let norm = |v: &[String]| v.iter().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
                // No action on an object and no route point is lost, whatever else changes
                let written = plan_lines(&pts);
                let objects = |v: &[String]| v.iter().filter(|l| matches!(parse_step(l), Step::ManipulateObject { .. })).count();
                let routes = |v: &[String]| v.iter().filter(|l| matches!(parse_step(l), Step::MoveTo { flag, .. } if flag != 0)).count();
                assert_eq!((objects(&written), routes(&written)), (objects(&t.steps), routes(&t.steps)), "{}", path.display());
                if odd == 0 && norm(&written) == norm(&t.steps) {
                    same += 1;
                }
            }
        }
        if teams > 0 {
            eprintln!("shipped plans: {same} of {teams} team plans round-trip");
            assert!(same * 10 >= teams * 9, "only {same} of {teams} team plans round-trip");
        }
    }
}
