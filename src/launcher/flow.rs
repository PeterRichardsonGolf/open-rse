//! The launcher's site map: every screen, where Back (B, Esc) goes from each, and the questions asked on the way out
//! (quit the launcher; leave a mission whose squad, kit or plan was changed). Pure: the window keeps a `Screen` and asks
//! here what a Back or an answer does.

use super::catalog::Mode;
use super::ops_gear::Page;

/// A screen of the launcher
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Campaign,
    Training,
    /// OPTIONS, opened on one of its groups
    Options(usize),
    Multiplayer,
    Replays,
    Ratings,
    Results,
    /// A page of the mission flow (MISSION, BRIEFING, OPERATORS, GEAR)
    Flow(Page),
}

impl Screen {
    /// Every screen, OPTIONS on its first group
    pub const ALL: [Screen; 14] = [
        Screen::Home,
        Screen::Campaign,
        Screen::Training,
        Screen::Options(0),
        Screen::Multiplayer,
        Screen::Replays,
        Screen::Ratings,
        Screen::Results,
        Screen::Flow(Page::Mission),
        Screen::Flow(Page::Briefing),
        Screen::Flow(Page::Operators),
        Screen::Flow(Page::Gear),
        Screen::Flow(Page::Plan),
        Screen::Flow(Page::Players),
    ];

    /// Whether it is a page of the mission flow
    pub fn in_flow(self) -> bool {
        matches!(self, Screen::Flow(_))
    }
}

/// OPTIONS' groups by place (the seven pages, START, CROSSHAIR, CONTROLS, MODS, LIBRARY): the first, which the OPTIONS prompt
/// opens, and CROSSHAIR
pub const FIRST_GROUP: usize = 0;
pub const CROSSHAIR_GROUP: usize = 8;

/// Where the mission flow was entered from: its MISSION page goes back there
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Home,
    Campaign,
    Training,
    /// MULTIPLAYER's split screen
    Multiplayer,
}

/// A question over the page, answered yes or no
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Close the launcher?
    Quit,
    /// Leave the changed mission for `to`?
    CancelMission { to: Screen },
    /// Leave the changed mission for another mission type (the type and the pick change only after a yes)?
    SwitchType(Mode),
    /// Leave the changed mission and close the launcher (the window's close button)?
    CancelAndQuit,
    /// Quitting with a plan's draft that cannot be written: try again, or quit without saving
    DraftUnsaved,
    /// START's question when the squad last played was not kept: start with what is left (the words say what)?
    StartFallback(String),
    /// PLAY's words for orders this version cannot do; yes starts
    PlaySkipping(String),
    /// A string table's question (`key`); yes goes to `yes`, when it names a screen
    Text { key: String, yes: Option<Screen> },
    /// Read another game folder, the squad built here dropped with this one's lists?
    ChangeFolder(std::path::PathBuf),
    /// Delete the rating file?
    ClearRatings(std::path::PathBuf),
    /// Delete the replay file?
    DeleteReplay(std::path::PathBuf),
    /// Delete one of the player's saved plans?
    DeletePlan { path: std::path::PathBuf, name: String },
    /// Delete the player's campaign (its pack, its folder, its record's file, its name and difficulty, `named` the words
    /// that say which campaign it is)? The game's SPM_PROMPT_TEXT, then those words
    DeleteCampaign { pack: String, folder: String, stem: String, name: String, named: String },
}

impl Ask {
    /// The string table's key of its words
    pub fn key(&self) -> &str {
        match self {
            Ask::Quit => "PROMPT_EXIT_TO_SYSTEM",
            Ask::CancelMission { .. } | Ask::SwitchType(_) => "PMBW_CANCEL_PROMPT",
            // The game's cancel question says nothing of quitting: the launcher's own words say both
            Ask::StartFallback(_) | Ask::PlaySkipping(_) | Ask::CancelAndQuit | Ask::DraftUnsaved | Ask::ClearRatings(_) | Ask::ChangeFolder(_) | Ask::DeletePlan { .. } => "",
            Ask::DeleteReplay(_) => "REP_PROMPT",
            Ask::Text { key, .. } => key,
            Ask::DeleteCampaign { .. } => "SPM_PROMPT_TEXT",
        }
    }

    /// The launcher's own words of the question, for an install whose string table has not its key
    pub fn own_words(&self) -> &str {
        match self {
            Ask::Quit => "Quit the launcher?",
            Ask::CancelAndQuit => "Leave the changed mission and quit the launcher?",
            Ask::DraftUnsaved => "Your plan could not be saved. Free some disk space, then try again.",
            Ask::StartFallback(words) | Ask::PlaySkipping(words) => words,
            Ask::ClearRatings(_) => "Delete this mission's ratings?",
            Ask::DeletePlan { .. } => "Delete this saved plan?",
            Ask::ChangeFolder(_) => "Change the game folder? The squad built here is dropped.",
            Ask::DeleteCampaign { .. } => "Delete this campaign?",
            other => own_word(other.key()).unwrap_or(""),
        }
    }
}

/// The launcher's own words for a string table key it shows, for an install whose table has not the key (a missing or
/// unread table): HOME's entries and their tooltips, the leave question, the difficulties
pub fn own_word(key: &str) -> Option<&'static str> {
    OWN_WORDS.iter().find(|(k, _)| *k == key).map(|(_, w)| *w)
}

const OWN_WORDS: [(&str, &str); 57] = [
    ("MMW_SINGLE_PLAYER", "Campaign"),
    ("MMW_CUSTOM_MISSION", "Custom mission"),
    ("MMW_MULTIPLAYER", "Multiplayer"),
    ("MMW_TRAINING", "Training"),
    ("MMW_OPTIONS", "Options"),
    ("MMW_REPLAYS", "Replays"),
    ("MMW_CREDITS", "Credits"),
    ("MMW_QUIT", "Quit"),
    ("MMW_SINGLE_PLAYER_TT", "Play a campaign, or start a new one"),
    ("MMW_CUSTOM_MISSION_TT", "Play one mission, set up as you choose"),
    ("MMW_MULTIPLAYER_TT", "Host or join a team game"),
    ("MMW_TRAINING_TT", "Practise on the training courses"),
    ("MMW_OPTIONS_TT", "The launcher's and the game's settings"),
    ("MMW_REPLAYS_TT", "Watch a recorded game"),
    ("MMW_CREDITS_TT", "The game's credits"),
    ("MMW_QUIT_TT", "Close the launcher"),
    ("PMBW_CANCEL_PROMPT", "Leave the changed mission?"),
    ("PROMPT_MAIN_MENU", "Go back to the main menu?"),
    ("PROMPT_REPLAYS_MENU", "Go back to the replays?"),
    ("REP_TITLE", "Replays"),
    ("REP_LIST_TITLE", "Replay list"),
    ("REP_VIEW", "View replay"),
    ("REP_EDIT_COMMENT", "Edit comment"),
    ("REP_DELETE", "Delete replay"),
    ("REP_EXIT", "Exit"),
    ("REP_PROMPT", "Delete this replay?"),
    ("REP_AM", "AM"),
    ("REP_PM", "PM"),
    ("SPM_NEW_CAMPAIGN", "New campaign"),
    ("SPM_RECRUIT", "Recruit"),
    ("SPM_VETERAN", "Veteran"),
    ("SPM_ELITE", "Elite"),
    ("CMW_ASSAULT", "Assault"),
    ("CMW_LONE_WOLF", "Lone wolf"),
    ("CMW_TERRORIST_HUNT", "Terrorist hunt"),
    ("CMW_HOSTAGE_RESCUE", "Hostage rescue"),
    ("CMW_DEFEND", "Defend"),
    ("CMW_RECON", "Recon"),
    ("CMW_RECRUIT", "Recruit"),
    ("CMW_VETERAN", "Veteran"),
    ("CMW_ELITE", "Elite"),
    ("MRW_TITLE", "Mission ratings"),
    ("MRW_LIST_1", "Missions"),
    ("MRW_LIST_2", "Ratings"),
    ("MRW_CLEAR", "Clear"),
    ("MRW_EXIT", "Exit"),
    ("MRW_DATE_TIME", "Date/Time"),
    ("MRW_OPERATIVE", "Operative"),
    ("MRW_TOTAL_ACCURACY", "Accuracy"),
    ("MRW_ELAPSED_TIME", "Time"),
    ("MRW_MISSION_RATING", "Rating"),
    ("TRAIN_TITLE", "Training"),
    ("TRAIN_SKILL_SETS", "Skill sets"),
    ("TRAIN_COURSES", "Courses"),
    ("TRAIN_LOAD", "Load"),
    ("TRAIN_OPTIONS", "Options"),
    ("TRAIN_MAIN", "Main menu"),
];

/// The launcher's own YES and NO, for an install whose string table has none
pub const OWN_YES: &str = "Yes";
pub const OWN_NO: &str = "No";

/// What a Back does
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Back {
    To(Screen),
    Ask(Ask),
    Quit,
}

/// Where the mission flow's MISSION page goes back to
fn origin_screen(origin: Origin) -> Screen {
    match origin {
        Origin::Home => Screen::Home,
        Origin::Campaign => Screen::Campaign,
        Origin::Training => Screen::Training,
        Origin::Multiplayer => Screen::Multiplayer,
    }
}

/// Back from `screen`: the screen it goes to, or the question asked first. `dirty`: the squad, a kit or the plan pick
/// changed since the flow was entered, so leaving the flow asks first (a yes leaves; the squad, kits and plan stay as
/// they are)
pub fn back(screen: Screen, origin: Origin, dirty: bool) -> Back {
    let to = match screen {
        Screen::Home => return Back::Ask(Ask::Quit),
        Screen::Campaign | Screen::Training | Screen::Options(_) | Screen::Multiplayer | Screen::Replays | Screen::Results => Screen::Home,
        Screen::Ratings => Screen::Flow(Page::Mission),
        Screen::Flow(Page::Mission) => origin_screen(origin),
        Screen::Flow(Page::Briefing) => Screen::Flow(Page::Mission),
        Screen::Flow(Page::Operators) => Screen::Flow(Page::Briefing),
        Screen::Flow(Page::Gear) => Screen::Flow(Page::Operators),
        // (with a PLAN tab the page itself goes there)
        Screen::Flow(Page::Plan | Page::Players) => Screen::Flow(Page::Gear),
    };
    leave(screen, to, dirty)
}

/// Going from `from` to `to`: asked first when it leaves a changed flow
pub fn leave(from: Screen, to: Screen, dirty: bool) -> Back {
    if from.in_flow() && !to.in_flow() && dirty {
        Back::Ask(Ask::CancelMission { to })
    } else {
        Back::To(to)
    }
}

/// What the answer to `ask` does: None leaves the page as it was
pub fn answer(ask: &Ask, yes: bool) -> Option<Back> {
    if !yes {
        return None;
    }
    match ask {
        Ask::Quit => Some(Back::Quit),
        Ask::CancelMission { to } => Some(Back::To(*to)),
        Ask::SwitchType(_) | Ask::StartFallback(_) | Ask::PlaySkipping(_) | Ask::ClearRatings(_) | Ask::ChangeFolder(_) | Ask::DeleteReplay(_) | Ask::DeletePlan { .. } | Ask::DeleteCampaign { .. } => None,
        Ask::CancelAndQuit => Some(Back::Quit),
        Ask::DraftUnsaved => Some(Back::Quit),
        Ask::Text { yes, .. } => yes.map(Back::To),
    }
}

/// What a HOME entry does: opens a screen, starts the game's credits, or closes the launcher
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    Open(Screen),
    Credits,
    Quit,
}

/// HOME's entries, each with its string table key, in the order of the game's main menu
pub const HOME: [(&str, Entry); 8] = [
    ("MMW_SINGLE_PLAYER", Entry::Open(Screen::Campaign)),
    ("MMW_CUSTOM_MISSION", Entry::Open(Screen::Flow(Page::Mission))),
    ("MMW_MULTIPLAYER", Entry::Open(Screen::Multiplayer)),
    ("MMW_TRAINING", Entry::Open(Screen::Training)),
    ("MMW_OPTIONS", Entry::Open(Screen::Options(0))),
    ("MMW_REPLAYS", Entry::Open(Screen::Replays)),
    ("MMW_CREDITS", Entry::Credits),
    ("MMW_QUIT", Entry::Quit),
];

/// What HOME's row `home_row` does (None past the last)
pub fn entry(home_row: usize) -> Option<Entry> {
    HOME.get(home_row).map(|(_, e)| *e)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINS: [Origin; 4] = [Origin::Home, Origin::Campaign, Origin::Training, Origin::Multiplayer];

    /// Section 2's list, written out: where Back goes from each screen with nothing changed
    fn spec_target(s: Screen, o: Origin) -> Back {
        match s {
            Screen::Home => Back::Ask(Ask::Quit),
            Screen::Flow(Page::Mission) => Back::To(match o {
                Origin::Home => Screen::Home,
                Origin::Campaign => Screen::Campaign,
                Origin::Training => Screen::Training,
                Origin::Multiplayer => Screen::Multiplayer,
            }),
            Screen::Flow(Page::Briefing) => Back::To(Screen::Flow(Page::Mission)),
            Screen::Flow(Page::Operators) => Back::To(Screen::Flow(Page::Briefing)),
            Screen::Flow(Page::Gear) => Back::To(Screen::Flow(Page::Operators)),
            Screen::Flow(Page::Plan | Page::Players) => Back::To(Screen::Flow(Page::Gear)),
            Screen::Ratings => Back::To(Screen::Flow(Page::Mission)),
            _ => Back::To(Screen::Home),
        }
    }

    #[test]
    fn every_screens_back_target_is_the_spec_s() {
        for s in Screen::ALL.into_iter().chain([Screen::Options(2), Screen::Options(5)]) {
            for o in ORIGINS {
                for dirty in [false, true] {
                    let want = match spec_target(s, o) {
                        // Out of a changed flow: asked first
                        Back::To(to) if s.in_flow() && !to.in_flow() && dirty => Back::Ask(Ask::CancelMission { to }),
                        other => other,
                    };
                    assert_eq!(back(s, o, dirty), want, "{s:?} from {o:?}, dirty {dirty}");
                }
            }
        }
    }

    #[test]
    fn leaving_a_changed_flow_asks_the_cancel_prompt() {
        let ask = back(Screen::Flow(Page::Mission), Origin::Home, true);
        assert_eq!(ask, Back::Ask(Ask::CancelMission { to: Screen::Home }));
        let Back::Ask(a) = ask else { unreachable!() };
        assert_eq!(a.key(), "PMBW_CANCEL_PROMPT");
        assert_eq!(answer(&a, true), Some(Back::To(Screen::Home)));
        assert_eq!(answer(&a, false), None, "no keeps the mission");
        // Nothing changed: no question
        assert_eq!(back(Screen::Flow(Page::Mission), Origin::Home, false), Back::To(Screen::Home));
        // Inside the flow nothing is asked, changed or not
        assert_eq!(back(Screen::Flow(Page::Gear), Origin::Home, true), Back::To(Screen::Flow(Page::Operators)));
        // The HOME crumb leaves the same way
        assert_eq!(leave(Screen::Flow(Page::Gear), Screen::Home, true), Back::Ask(Ask::CancelMission { to: Screen::Home }));
        assert_eq!(leave(Screen::Flow(Page::Gear), Screen::Home, false), Back::To(Screen::Home));
    }

    #[test]
    fn home_back_asks_quit_once_and_no_keeps_home() {
        let Back::Ask(a) = back(Screen::Home, Origin::Home, false) else { panic!("HOME's Back asks") };
        assert_eq!(a, Ask::Quit);
        assert_eq!(a.key(), "PROMPT_EXIT_TO_SYSTEM");
        assert_eq!(answer(&Ask::Quit, false), None);
        assert_eq!(answer(&Ask::Quit, true), Some(Back::Quit));
        let text = Ask::Text { key: "K".into(), yes: Some(Screen::Replays) };
        assert_eq!(answer(&text, true), Some(Back::To(Screen::Replays)));
        assert_eq!(answer(&Ask::Text { key: "K".into(), yes: None }, true), None);
    }

    #[test]
    fn campaign_origin_returns_to_campaign() {
        assert_eq!(back(Screen::Flow(Page::Mission), Origin::Campaign, false), Back::To(Screen::Campaign));
        assert_eq!(back(Screen::Flow(Page::Mission), Origin::Campaign, true), Back::Ask(Ask::CancelMission { to: Screen::Campaign }));
        assert_eq!(back(Screen::Campaign, Origin::Campaign, false), Back::To(Screen::Home));
    }

    #[test]
    fn home_entries_are_the_main_menus_eight_in_its_order() {
        let keys: Vec<&str> = HOME.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, ["MMW_SINGLE_PLAYER", "MMW_CUSTOM_MISSION", "MMW_MULTIPLAYER", "MMW_TRAINING", "MMW_OPTIONS", "MMW_REPLAYS", "MMW_CREDITS", "MMW_QUIT"]);
        assert_eq!(entry(0), Some(Entry::Open(Screen::Campaign)));
        assert_eq!(entry(1), Some(Entry::Open(Screen::Flow(Page::Mission))));
        assert_eq!(entry(4), Some(Entry::Open(Screen::Options(0))));
        assert_eq!(entry(6), Some(Entry::Credits));
        assert_eq!(entry(7), Some(Entry::Quit));
        assert_eq!(entry(8), None);
    }
}
