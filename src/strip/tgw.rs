//! The team column: four strips, one for each team (blue, red, green, gold), each with its words,
//! the marker of the team the player controls and a light for each of its members; and the two
//! global buttons under it.

use crate::shell::tables::Tables;
use crate::shell::Draw;

use super::{frame_at, part_rect, Measure, Part, StripFacts, WORD_FONT};

/// The teams' colours, by team number: the names the art's files begin with
pub(super) const COLOURS: [&str; 4] = ["blue", "red", "green", "gold"];

/// A strip is 21 tall and the next is 3 below it; the art of each has four frames
const STRIP_STEP: f32 = 24.0;
const STRIP_FRAMES: u32 = 4;
/// The control marker's place in a strip, and where its words start (their line is centred on 10)
const MARKER_X: f32 = 107.0;
const WORDS_AT: [f32; 2] = [20.0, 10.0];
/// The words are cut at this width
const WORDS_WIDTH: f32 = 82.0;
/// The first light's place in a strip, and how far the next is below it (the light is 4 tall)
const LIGHT_AT: [f32; 2] = [4.0, 1.0];
const LIGHT_STEP: f32 = 5.0;
const LIGHT_FRAMES: u32 = 4;

/// The two global buttons' places in the panel. Each file has four frames; the first is off and
/// the second is on. The others are never shown, and there is no hover or pressed frame.
const HOLD_AT: [f32; 2] = [530.0, 99.0];
const SNIPER_AT: [f32; 2] = [580.0, 99.0];
const BUTTON_FRAMES: u32 = 4;

/// The column's draws in the column's own units (its top left is 0, 0)
pub fn tgw_in_column(f: &StripFacts, t: &Tables, m: &dyn Measure) -> Vec<Draw> {
    let mut out = Vec::new();
    for (k, colour) in COLOURS.iter().enumerate() {
        let team = f.teams[k].as_ref();
        let y = k as f32 * STRIP_STEP;
        out.push(frame_at(&format!("{colour}_team"), STRIP_FRAMES, team.is_some_and(|t| t.flash) as u32, 0.0, y));
        out.push(frame_at(&format!("{colour}_teamcontrol"), STRIP_FRAMES, (f.controlled == Some(k)) as u32, MARKER_X, y));
        let Some(team) = team else { continue };
        // A team of five or six (the team_size setting) has more men than its strip has room for lights: those past
        // the room are not drawn, so none spills onto the next strip (the strip's light layout for them waits on a design)
        for (n, &light) in team.lights.iter().enumerate().take((STRIP_STEP / LIGHT_STEP) as usize) {
            out.push(frame_at("team_healthlite", LIGHT_FRAMES, light as u32, LIGHT_AT[0], y + LIGHT_AT[1] + LIGHT_STEP * n as f32));
        }
        // The title and the action's words share one place on the strip's middle line
        let words = [(t.text(&team.title_key), "RSC_TIW_TITLE"), (action_words(team, t), "RSC_TIW_ACTION")];
        for (text, colour) in words {
            let text = cut_to(m, &text, WORDS_WIDTH);
            if !text.is_empty() {
                let at_y = (WORDS_AT[1] - m.height(WORD_FONT) / 2.0).trunc();
                out.push(Draw::Text { font: WORD_FONT.to_string(), gap: None, text, x: WORDS_AT[0], y: y + at_y, colour: t.colour(Some(colour)) });
            }
        }
    }
    out
}

/// The action words, with the go code's letter after them
fn action_words(team: &super::TeamFacts, t: &Tables) -> String {
    let key = |k: &Option<String>| k.as_deref().map(|k| t.text(k)).unwrap_or_default();
    format!("{}{}{}", key(&team.action_key), key(&team.suffix_key), team.tail.as_deref().unwrap_or(""))
}

/// The text with characters taken off its end until it fits the width
fn cut_to(m: &dyn Measure, text: &str, width: f32) -> String {
    let mut text = text.to_string();
    while !text.is_empty() && m.width(WORD_FONT, &text) > width {
        text.pop();
    }
    text
}

/// The column's draws in the panel's units
pub fn tgw_draws(f: &StripFacts, t: &Tables, m: &dyn Measure) -> Vec<Draw> {
    let [x, y, ..] = part_rect(Part::Teams);
    super::shifted(tgw_in_column(f, t, m), [x, y])
}

/// The global hold and global sniper buttons, in the panel's units
pub fn button_draws(hold_on: bool, sniper_on: bool) -> Vec<Draw> {
    vec![
        frame_at("act_globalholdbtn", BUTTON_FRAMES, hold_on as u32, HOLD_AT[0], HOLD_AT[1]),
        frame_at("act_globalsniperbtn", BUTTON_FRAMES, sniper_on as u32, SNIPER_AT[0], SNIPER_AT[1]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strip::fakes::{tables, Fixed};
    use crate::strip::TeamFacts;

    fn team(action: Option<&str>, lights: &[u8]) -> TeamFacts {
        TeamFacts { flash: true, states: vec![0], suffix_key: None, tail: None, title_key: "TGW_TEAM_1".into(), action_key: action.map(str::to_string), lights: lights.to_vec() }
    }

    fn four() -> StripFacts {
        let mut f = StripFacts::default();
        for k in 0..4 {
            f.teams[k] = Some(team(Some("TEAM_ACTION_ASSAULTING"), &[0]));
        }
        f
    }

    fn bitmaps(d: &[Draw], name: &str) -> Vec<(u32, f32, f32)> {
        d.iter().filter_map(|d| match d { Draw::Bitmap { name: n, frame, x, y, .. } if n == name => Some((*frame, *x, *y)), _ => None }).collect()
    }

    fn texts(d: &[Draw]) -> Vec<(String, f32, f32, [u8; 3])> {
        d.iter().filter_map(|d| match d { Draw::Text { text, x, y, colour, .. } => Some((text.clone(), *x, *y, *colour)), _ => None }).collect()
    }

    #[test]
    fn tgw_stacks_four_strips_three_apart() {
        let d = tgw_in_column(&four(), &tables(), &Fixed(7.0, 10.0));
        for (k, c) in ["blue", "red", "green", "gold"].iter().enumerate() {
            assert_eq!(bitmaps(&d, &format!("{c}_team")), vec![(1, 0.0, 24.0 * k as f32)], "{c}");
        }
        // In the panel they are at the column's place
        let d = tgw_draws(&four(), &tables(), &Fixed(7.0, 10.0));
        assert_eq!(bitmaps(&d, "gold_team"), vec![(1, 518.0, 76.0)]);
    }

    #[test]
    fn missing_teams_draw_their_empty_frame() {
        let mut f = StripFacts::default();
        f.teams[0] = Some(team(Some("TEAM_ACTION_ASSAULTING"), &[0, 1]));
        let d = tgw_in_column(&f, &tables(), &Fixed(7.0, 10.0));
        assert_eq!(bitmaps(&d, "blue_team"), vec![(1, 0.0, 0.0)], "flashing");
        for c in ["red", "green", "gold"] {
            let at = bitmaps(&d, &format!("{c}_team"));
            assert_eq!(at.len(), 1);
            assert_eq!(at[0].0, 0, "{c}: the first frame");
        }
        // Three strips with no words and no lights: the text and lights are the first team's
        assert_eq!(texts(&d).len(), 1);
        assert_eq!(bitmaps(&d, "team_healthlite").len(), 2);
        // A team with no flash has the first frame as well
        f.teams[0].as_mut().unwrap().flash = false;
        assert_eq!(bitmaps(&tgw_in_column(&f, &tables(), &Fixed(7.0, 10.0)), "blue_team")[0].0, 0);
    }

    #[test]
    fn a_takeover_moves_the_control_marker() {
        let mut f = four();
        f.controlled = Some(2);
        let d = tgw_in_column(&f, &tables(), &Fixed(7.0, 10.0));
        let frame = |c: &str| bitmaps(&d, &format!("{c}_teamcontrol"));
        assert_eq!(frame("green"), vec![(1, 107.0, 48.0)]);
        for c in ["blue", "red", "gold"] {
            assert_eq!(frame(c), vec![(0, 107.0, 24.0 * ["blue", "red", "green", "gold"].iter().position(|x| *x == c).unwrap() as f32)]);
        }
    }

    #[test]
    fn health_lights_stack_down_by_five_with_the_fallen_last() {
        let mut f = StripFacts::default();
        f.teams[1] = Some(team(None, &[0, 1, 3, 2]));
        let d = tgw_in_column(&f, &tables(), &Fixed(7.0, 10.0));
        assert_eq!(bitmaps(&d, "team_healthlite"), vec![(0, 4.0, 25.0), (1, 4.0, 30.0), (3, 4.0, 35.0), (2, 4.0, 40.0)]);
    }

    #[test]
    fn a_team_of_six_draws_the_lights_its_strip_holds_and_none_past_it() {
        let mut f = StripFacts::default();
        f.teams[0] = Some(team(None, &[0, 0, 0, 0, 0, 0]));
        let d = tgw_in_column(&f, &tables(), &Fixed(7.0, 10.0));
        let lights = bitmaps(&d, "team_healthlite");
        assert_eq!(lights.len(), 4, "{lights:?}");
        assert!(lights.iter().all(|(_, _, y)| *y + LIGHT_STEP <= STRIP_STEP), "inside the strip: {lights:?}");
    }

    #[test]
    fn the_words_are_the_games_and_sit_where_the_strip_says() {
        let d = tgw_in_column(&four(), &tables(), &Fixed(7.0, 10.0));
        // On the strip's middle line (10), centred as to its height; the strip's own colour for them
        assert_eq!(texts(&d)[0], ("ASSAULTING".to_string(), 20.0, 5.0, [0, 18, 0]));
        assert_eq!(texts(&d)[1].2, 29.0);
    }

    #[test]
    fn action_text_wider_than_82_is_cut() {
        let mut f = StripFacts::default();
        f.teams[0] = Some(team(Some("TEAM_ACTION_ASSAULTING"), &[]));
        // 10 characters of 10 wide: 100, cut to what fits in 82
        let d = tgw_in_column(&f, &tables(), &Fixed(10.0, 10.0));
        assert_eq!(texts(&d)[0].0, "ASSAULTI");
        let d = tgw_in_column(&f, &tables(), &Fixed(8.0, 10.0));
        assert_eq!(texts(&d)[0].0, "ASSAULTING", "80 wide fits");
    }

    #[test]
    fn the_title_has_its_colour_and_shows_when_the_game_has_words_for_it() {
        let mut t = tables();
        t.strings.insert("TGW_TEAM_1".into(), "ALPHA".into());
        t.colours.insert("RSC_TIW_TITLE".into(), [1, 2, 3]);
        t.colours.insert("RSC_TIW_ACTION".into(), [4, 5, 6]);
        let d = tgw_in_column(&four(), &t, &Fixed(7.0, 10.0));
        let (title, action) = (&texts(&d)[0], &texts(&d)[1]);
        assert_eq!((title.0.as_str(), title.3), ("ALPHA", [1, 2, 3]));
        assert_eq!((action.0.as_str(), action.3), ("ASSAULTING", [4, 5, 6]));
    }

    #[test]
    fn hold_and_sniper_buttons_draw_off_then_on_frames() {
        let d = button_draws(false, false);
        assert_eq!(bitmaps(&d, "act_globalholdbtn"), vec![(0, 530.0, 99.0)]);
        assert_eq!(bitmaps(&d, "act_globalsniperbtn"), vec![(0, 580.0, 99.0)]);
        let d = button_draws(true, false);
        assert_eq!(bitmaps(&d, "act_globalholdbtn")[0].0, 1);
        assert_eq!(bitmaps(&d, "act_globalsniperbtn")[0].0, 0);
        let d = button_draws(false, true);
        assert_eq!(bitmaps(&d, "act_globalholdbtn")[0].0, 0);
        assert_eq!(bitmaps(&d, "act_globalsniperbtn")[0].0, 1);
    }

    #[test]
    fn the_buttons_never_use_the_lettered_variants() {
        for (h, s) in [(false, false), (true, true)] {
            for d in button_draws(h, s) {
                let Draw::Bitmap { name, .. } = d else { continue };
                for suffix in ["_b", "_d", "_g", "_r"] {
                    assert!(!name.ends_with(suffix), "{name}");
                }
            }
        }
    }
}
