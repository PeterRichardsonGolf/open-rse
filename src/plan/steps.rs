//! The steps of a player team's plan, typed. Each line between `BeginPlan` and `EndPlan` of a
//! plan file is one step: a word and its arguments. Arguments are kept as the files give them.
//! What a field means is written where it is known; where it is only a guess from the names
//! the game uses for it (its interface strings), the doc says "probably". A line that is not
//! one of these words, or whose arguments do not fit, is `Other` with the line as written: it
//! never fails the plan.

type V3 = [f32; 3];

/// How a team engages: the first of the two `ROE` words a plan sets, as the data writes them
/// (the planner calls them assault, infiltrate, recon and escort)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoeMode {
    Engage,
    SilentEngage,
    Recon,
    Escort,
}

/// How fast a team moves: the second `ROE` word (the planner's speeds)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoeSpeed {
    Normal,
    Blitz,
    Cautious,
}

/// The kind of grenade a `GrenadeRoom` throws. The data has no smoke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grenade {
    Flashbang,
    FragGrenade,
}

/// One step of a team's plan
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// `MoveTo x y z flag`: go to the point. The flag is 0 or 1; its meaning is unknown (0
    /// tends to sit at corners and stops, 1 on straight legs).
    MoveTo { at: V3, flag: i32 },
    /// `ROE Engage|SilentEngage|Recon|Escort`: the team's mode
    Mode(RoeMode),
    /// `ROE Normal|Blitz|Cautious`: the team's speed
    Speed(RoeSpeed),
    /// `WaitFor n`: wait for a go code, 0..3 for Alpha..Delta (probably). -1 is used right
    /// before `ManipulateObject`, no go code named: its meaning is unknown.
    WaitFor { code: i32 },
    /// `Cover x y z  x y z  n`: stand at the second point covering the first. `code` is 0..3
    /// (probably the go code that releases it, Alpha..Delta); the interface says a go code must
    /// be set for it.
    Cover { at: V3, watch: V3, code: i32 },
    /// `Defend x y z n`: hold the point. `code` as for `Cover`.
    Defend { at: V3, code: i32 },
    /// `Snipe x y z  x y z  n`: shoot from the second point at the first. `code` as for `Cover`.
    Snipe { at: V3, target: V3, code: i32 },
    /// `ManipulateObject "name"`: work a map object by its name ("bomb1", "phone", "security"...)
    ManipulateObject { name: String },
    /// `GrenadeRoom Flashbang|FragGrenade n x y z`: throw a grenade into the room through the
    /// doorway near the point. `n` is the go code that releases the throw, -1 for none (the original
    /// keeps it as the node's go code; -1 in all but 3 steps of the data, which have 0).
    GrenadeRoom { grenade: Grenade, n: i32, at: V3 },
    /// `BreachDoor x y z n`: breach the door at the point. `n` is the go code that sets the
    /// charge off, -1 for none (the original's parser keeps it as the node's go code).
    BreachDoor { at: V3, n: i32 },
    /// `ClearRoom x y z`: the team goes into the room at the point, each to a sector of it. The
    /// original has the step but no plan of the data uses it, so the words of its line are a
    /// guess; the room orders put it after their own step when the setting asks.
    ClearRoom { at: V3 },
    /// A line not understood, as written
    Other(String),
}

/// Parses one line of a plan. The words are matched without regard to case.
pub fn parse_step(line: &str) -> Step {
    let f = super::fields(line);
    let other = || Step::Other(line.to_string());
    let Some((word, args)) = f.split_first() else { return other() };
    let int = |s: &String| s.parse::<i32>().ok();
    let num = |s: &String| s.parse::<f32>().ok();
    let point = |a: &[String]| -> Option<V3> { Some([num(a.first()?)?, num(a.get(1)?)?, num(a.get(2)?)?]) };
    let is = |w: &str| word.eq_ignore_ascii_case(w);
    let step = (|| -> Option<Step> {
        Some(match () {
            _ if is("MoveTo") && args.len() == 4 => Step::MoveTo { at: point(args)?, flag: int(&args[3])? },
            _ if is("ROE") && args.len() == 1 => {
                let w = &args[0];
                let m = |n: &str| w.eq_ignore_ascii_case(n);
                match () {
                    _ if m("Engage") => Step::Mode(RoeMode::Engage),
                    _ if m("SilentEngage") => Step::Mode(RoeMode::SilentEngage),
                    _ if m("Recon") => Step::Mode(RoeMode::Recon),
                    _ if m("Escort") => Step::Mode(RoeMode::Escort),
                    _ if m("Normal") => Step::Speed(RoeSpeed::Normal),
                    _ if m("Blitz") => Step::Speed(RoeSpeed::Blitz),
                    _ if m("Cautious") => Step::Speed(RoeSpeed::Cautious),
                    _ => return None,
                }
            }
            _ if is("WaitFor") && args.len() == 1 => Step::WaitFor { code: int(&args[0])? },
            _ if is("Cover") && args.len() == 7 => Step::Cover { at: point(&args[3..])?, watch: point(args)?, code: int(&args[6])? },
            _ if is("Defend") && args.len() == 4 => Step::Defend { at: point(args)?, code: int(&args[3])? },
            _ if is("Snipe") && args.len() == 7 => Step::Snipe { at: point(&args[3..])?, target: point(args)?, code: int(&args[6])? },
            _ if is("ManipulateObject") && args.len() == 1 => Step::ManipulateObject { name: args[0].clone() },
            _ if is("GrenadeRoom") && args.len() == 5 => {
                let grenade = if args[0].eq_ignore_ascii_case("Flashbang") {
                    Grenade::Flashbang
                } else if args[0].eq_ignore_ascii_case("FragGrenade") {
                    Grenade::FragGrenade
                } else {
                    return None;
                };
                Step::GrenadeRoom { grenade, n: int(&args[1])?, at: point(&args[2..])? }
            }
            _ if is("BreachDoor") && args.len() == 4 => Step::BreachDoor { at: point(args)?, n: int(&args[3])? },
            _ if is("ClearRoom") && args.len() == 3 => Step::ClearRoom { at: point(args)? },
            _ => return None,
        })
    })();
    step.unwrap_or_else(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_step_word_parses_with_its_arguments() {
        assert_eq!(parse_step("MoveTo 1 2.5 -3 1"), Step::MoveTo { at: [1.0, 2.5, -3.0], flag: 1 });
        assert_eq!(parse_step("ROE Engage"), Step::Mode(RoeMode::Engage));
        assert_eq!(parse_step("ROE SilentEngage"), Step::Mode(RoeMode::SilentEngage));
        assert_eq!(parse_step("ROE Recon"), Step::Mode(RoeMode::Recon));
        assert_eq!(parse_step("ROE Escort"), Step::Mode(RoeMode::Escort));
        assert_eq!(parse_step("ROE Normal"), Step::Speed(RoeSpeed::Normal));
        assert_eq!(parse_step("ROE Blitz"), Step::Speed(RoeSpeed::Blitz));
        assert_eq!(parse_step("ROE Cautious"), Step::Speed(RoeSpeed::Cautious));
        assert_eq!(parse_step("WaitFor 2"), Step::WaitFor { code: 2 });
        assert_eq!(parse_step("WaitFor -1"), Step::WaitFor { code: -1 });
        assert_eq!(parse_step("Cover 1 2 3  4 5 6  1"), Step::Cover { at: [4.0, 5.0, 6.0], watch: [1.0, 2.0, 3.0], code: 1 });
        assert_eq!(parse_step("Defend 1 2 3  0"), Step::Defend { at: [1.0, 2.0, 3.0], code: 0 });
        assert_eq!(parse_step("Snipe 1 2 3 4 5 6 2"), Step::Snipe { at: [4.0, 5.0, 6.0], target: [1.0, 2.0, 3.0], code: 2 });
        assert_eq!(parse_step("ManipulateObject \"Upstairs Phone\""), Step::ManipulateObject { name: "Upstairs Phone".into() });
        assert_eq!(parse_step("GrenadeRoom Flashbang -1 1 2 3"), Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [1.0, 2.0, 3.0] });
        assert_eq!(parse_step("GrenadeRoom FragGrenade 0 1 2 3"), Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: 0, at: [1.0, 2.0, 3.0] });
        assert_eq!(parse_step("BreachDoor 1 2 3 -1"), Step::BreachDoor { at: [1.0, 2.0, 3.0], n: -1 });
        assert_eq!(parse_step("ClearRoom 1 2 3"), Step::ClearRoom { at: [1.0, 2.0, 3.0] });
        assert_eq!(parse_step("MOVETO 1 2 3 0"), Step::MoveTo { at: [1.0, 2.0, 3.0], flag: 0 }, "case does not matter");
    }

    // A sniper team's step from a shipped plan: the first place is the terrorist it is to shoot
    // (the guard on the ramp stands there), the second is where the sniper lies, near its route.
    // Read the other way round, the sniper walks up to the guard.
    #[test]
    fn snipe_and_cover_go_to_the_second_place_and_watch_the_first() {
        let snipe = parse_step("Snipe 37417.2 32767 36558.3 28856.2 33006.5 30817.7 1");
        assert_eq!(snipe, Step::Snipe { at: [28856.2, 33006.5, 30817.7], target: [37417.2, 32767.0, 36558.3], code: 1 });
        let cover = parse_step("Cover 33658.8 32387 29479.6  34093.1 32467 29301.8 1");
        assert_eq!(cover, Step::Cover { at: [34093.1, 32467.0, 29301.8], watch: [33658.8, 32387.0, 29479.6], code: 1 });
    }

    #[test]
    fn what_is_not_understood_is_kept_as_written() {
        for line in ["ClearRoom 1 2", "ROE Advance", "MoveTo 1 2", "MoveTo a b c 0", "GrenadeRoom Smoke -1 1 2 3", "WaitFor", ""] {
            assert_eq!(parse_step(line), Step::Other(line.to_string()), "{line}");
        }
    }
}
