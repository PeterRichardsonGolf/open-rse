//! The mission notice on screen: two lines in the middle at the top of the view, for a few seconds of real time, and
//! the narrator's two sounds one after the other. What is said and when is the conditions' (`objectives::Notice`).

use std::collections::HashMap;

use crate::objectives::Notice;
use crate::shell::tables::Rgb;
use crate::shell::Draw;
use crate::strip::Measure;

/// Seconds of real time a notice stays
pub const STAYS: f64 = 5.0;
/// The fonts of the two lines
pub const FONTS: [&str; 2] = ["IMPACT24_A", "IMPACT18_A"];

/// The first line's place down from the view's top, the box's margin (also the gap between the lines), and how far
/// under the two lines' heights the box ends
const TOP: f32 = 30.0;
const EDGE: f32 = 4.0;
const UNDER: f32 = 17.0;

/// The notice on screen, if any
#[derive(Clone, Debug, Default)]
pub struct Board {
    up: Option<Up>,
}

#[derive(Clone, Debug)]
struct Up {
    notice: Notice,
    since: f64,
    /// Which of the two sounds is due next, and when the one before it has ended
    next: usize,
    quiet_at: f64,
}

impl Board {
    /// A notice raised at `now`: it takes the place of the one up, and its time starts again
    pub fn push(&mut self, notice: Notice, now: f64) {
        self.up = Some(Up { notice, since: now, next: 0, quiet_at: now });
    }

    /// The notice up at `now`
    pub fn shown(&self, now: f64) -> Option<&Notice> {
        self.up.as_ref().filter(|u| now - u.since < STAYS).map(|u| &u.notice)
    }

    /// The sound to start at `now`, if one is due: `length` says how long a file plays, none where the game has no
    /// such file
    pub fn sound(&mut self, now: f64, mut length: impl FnMut(&str) -> Option<f32>) -> Option<String> {
        let up = self.up.as_mut().filter(|u| now - u.since < STAYS && now >= u.quiet_at)?;
        while let Some(name) = up.notice.sounds.get(up.next) {
            up.next += 1;
            if name.is_empty() {
                continue;
            }
            // The narrator's files are in the language's folder
            let file = format!("{}/{name}", crate::langpath::BASE);
            if let Some(seconds) = length(&file) {
                up.quiet_at = now + f64::from(seconds);
                return Some(file);
            }
        }
        None
    }
}

/// The two lines of `notice` in the words `text` has for its ids
pub fn words(notice: &Notice, text: impl Fn(&str) -> Option<String>) -> [String; 2] {
    let word = |id: &str| text(id).unwrap_or_else(|| id.to_string());
    [notice.title.map(word).concat(), word(&notice.text)]
}

/// The box and the two lines for a view `width` units wide, by the game's colours; nothing without them
pub fn draws(words: &[String; 2], colours: &HashMap<String, Rgb>, sizes: &impl Measure, width: f32) -> Vec<Draw> {
    let (Some(&ink), Some(&ground)) = (colours.get("RSC_PNB_TEXT"), colours.get("RSC_PNB_BACKGROUND")) else { return Vec::new() };
    let middle = (width / 2.0).floor();
    let wide = [0, 1].map(|i| sizes.width(FONTS[i], &words[i]));
    let high = FONTS.map(|f| sizes.height(f));
    let box_wide = wide[0].max(wide[1]);
    let top = TOP - EDGE;
    let fill = Draw::Fill { rect: [middle - (box_wide / 2.0).floor() - EDGE, top, box_wide + 2.0 * EDGE, TOP + high[0] + high[1] + UNDER - top], colour: ground };
    let line = |i: usize, y: f32| Draw::Text { font: FONTS[i].to_string(), gap: None, text: words[i].clone(), x: middle - (wide[i] / 2.0).floor(), y, colour: ink };
    vec![fill, line(0, TOP), line(1, TOP + high[0] + EDGE)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(text: &str, first: &str, second: &str) -> Notice {
        Notice { title: ["VC_GEN_OBJECTIVE", "VC_GEN_SUCCESS"], text: text.into(), sounds: [first.into(), second.into()] }
    }

    #[test]
    fn a_notice_stays_five_seconds_and_a_new_one_starts_them_again() {
        let mut b = Board::default();
        assert!(b.shown(0.0).is_none());
        b.push(notice("A", "", ""), 10.0);
        assert_eq!(b.shown(14.9).map(|n| n.text.as_str()), Some("A"));
        assert!(b.shown(15.0).is_none());
        b.push(notice("A", "", ""), 20.0);
        b.push(notice("B", "", ""), 23.0);
        assert_eq!(b.shown(27.9).map(|n| n.text.as_str()), Some("B"));
        assert!(b.shown(28.0).is_none());
    }

    #[test]
    fn the_second_sound_starts_when_the_first_has_ended() {
        let mut b = Board::default();
        b.push(notice("A", "na_fail.wav", "na_host.wav"), 0.0);
        let two = |_: &str| Some(2.0);
        assert_eq!(b.sound(0.0, two).as_deref(), Some("english/na_fail.wav"));
        assert_eq!(b.sound(1.9, two), None);
        assert_eq!(b.sound(2.0, two).as_deref(), Some("english/na_host.wav"));
        assert_eq!(b.sound(4.5, two), None, "each once");
    }

    #[test]
    fn an_empty_or_missing_file_is_passed_over() {
        let mut b = Board::default();
        b.push(notice("A", "", "na_comp.wav"), 0.0);
        assert_eq!(b.sound(0.0, |_| Some(1.0)).as_deref(), Some("english/na_comp.wav"));
        b.push(notice("A", "none.wav", "na_comp.wav"), 0.0);
        let only = |n: &str| n.ends_with("na_comp.wav").then_some(1.0);
        assert_eq!(b.sound(0.0, only).as_deref(), Some("english/na_comp.wav"));
    }

    #[test]
    fn the_chain_stops_when_the_notice_goes() {
        let mut b = Board::default();
        b.push(notice("A", "a.wav", "b.wav"), 0.0);
        assert!(b.sound(0.0, |_| Some(6.0)).is_some());
        assert_eq!(b.sound(6.0, |_| Some(6.0)), None);
    }

    /// Every character 10 wide in the first font and 8 in the second, lines 24 and 18 high
    struct Sizes;
    impl Measure for Sizes {
        fn width(&self, font: &str, text: &str) -> f32 {
            text.len() as f32 * if font == FONTS[0] { 10.0 } else { 8.0 }
        }
        fn height(&self, font: &str) -> f32 {
            if font == FONTS[0] { 24.0 } else { 18.0 }
        }
    }

    #[test]
    fn the_lines_are_centred_from_thirty_down_in_a_box_around_the_wider() {
        let colours: HashMap<String, Rgb> = [("RSC_PNB_TEXT".to_string(), [1, 2, 3]), ("RSC_PNB_BACKGROUND".to_string(), [4, 5, 6])].into();
        let words = ["Objective Success".to_string(), "Disarm the bomb".to_string()];
        let d = draws(&words, &colours, &Sizes, 640.0);
        // The first line is 170 wide, the second 120
        assert_eq!(d[0], Draw::Fill { rect: [231.0, 26.0, 178.0, 63.0], colour: [4, 5, 6] });
        assert_eq!(d[1], Draw::Text { font: FONTS[0].into(), gap: None, text: words[0].clone(), x: 235.0, y: 30.0, colour: [1, 2, 3] });
        assert_eq!(d[2], Draw::Text { font: FONTS[1].into(), gap: None, text: words[1].clone(), x: 260.0, y: 58.0, colour: [1, 2, 3] });
        assert_eq!(d.len(), 3);
        assert!(draws(&words, &HashMap::new(), &Sizes, 640.0).is_empty());
    }

    #[test]
    fn the_first_line_is_the_two_strings_as_they_stand() {
        let text = |id: &str| match id {
            "VC_GEN_OBJECTIVE" => Some("Objective ".to_string()),
            "VC_GEN_SUCCESS" => Some("Success".to_string()),
            _ => None,
        };
        assert_eq!(words(&notice("A", "", ""), text), ["Objective Success".to_string(), "A".to_string()]);
    }

    #[test]
    fn the_games_own_table_says_objective_success() {
        let Some(_) = crate::levels::game_text("VC_GEN_OBJECTIVE") else {
            eprintln!("SKIPPED: no string table");
            return;
        };
        assert_eq!(words(&notice("VC_GEN_RESCUE_ALL_HOSTAGES", "", ""), crate::levels::game_text)[0], "Objective Success");
    }
}
