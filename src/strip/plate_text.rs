//! The text a mission plate brings up on the classic HUD: lines at the top left of the 3D view, each staying for its time, in the
//! game's chat colours from the top down.

use std::collections::HashMap;

use crate::shell::tables::Rgb;
use crate::shell::Draw;

/// Seconds of real time a line stays (on while the game is paused), and the most lines at once
pub const STAYS: f64 = 25.0;
pub const MOST: usize = 10;
/// The first line's place in the view, the pitch of the lines, and what the wrap leaves of the view's width
pub const PLACE: [f32; 2] = [8.0, 8.0];
pub const PITCH: f32 = 17.0;
pub const MARGIN: f32 = 16.0;
pub const FONT: &str = "OCRB12";

/// The texts said, each with the real time it was said at
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlateLines {
    said: Vec<(f64, String)>,
}

impl PlateLines {
    /// A text said at `now`: always lines of its own, also when the same words are still up
    pub fn push(&mut self, text: &str, now: f64) {
        self.said.push((now, text.to_string()));
        // No more texts are kept than lines can show
        if self.said.len() > MOST {
            self.said.remove(0);
        }
    }

    /// Whether any text is up at `now`: the status lines, which have the same place, then make room for it
    pub fn up(&self, now: f64) -> bool {
        self.said.iter().any(|(at, _)| now - at < STAYS)
    }

    /// The lines up at `now`, the oldest first, each text wrapped by `wrap`
    pub fn lines(&mut self, now: f64, wrap: impl Fn(&str) -> Vec<String>) -> Vec<String> {
        self.said.retain(|(at, _)| now - at < STAYS);
        let mut out: Vec<String> = self.said.iter().flat_map(|(_, t)| wrap(t)).collect();
        out.drain(..out.len().saturating_sub(MOST));
        out
    }
}

/// The draws of `lines` for a view whose top left is the grid's zero, by the game's colours: none for a line whose colour the game
/// does not name
pub fn draws(lines: &[String], colours: &HashMap<String, Rgb>) -> Vec<Draw> {
    lines.iter().enumerate().filter_map(|(i, line)| {
        let colour = *colours.get(&format!("RSC_CW_CHAT_{}", i / 2 + 1))?;
        Some(Draw::Text { font: FONT.to_string(), gap: None, text: line.clone(), x: PLACE[0], y: PLACE[1] + PITCH * i as f32, colour })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn halves(t: &str) -> Vec<String> {
        t.split('|').map(str::to_string).collect()
    }

    #[test]
    fn each_line_stays_25_seconds_and_a_text_said_again_is_another_line() {
        let mut p = PlateLines::default();
        p.push("Welcome", 100.0);
        p.push("Welcome", 101.0);
        assert_eq!(p.lines(101.0, halves), ["Welcome", "Welcome"]);
        assert_eq!(p.lines(124.9, halves), ["Welcome", "Welcome"]);
        assert_eq!(p.lines(125.0, halves), ["Welcome"]);
        assert!(p.lines(126.0, halves).is_empty());
    }

    #[test]
    fn a_text_is_up_for_as_long_as_its_lines_are_shown() {
        let mut p = PlateLines::default();
        assert!(!p.up(100.0));
        p.push("Welcome", 100.0);
        assert!(p.up(100.0) && p.up(124.9));
        assert!(!p.up(125.0));
    }

    #[test]
    fn at_most_ten_wrapped_lines_and_the_oldest_goes_first() {
        let mut p = PlateLines::default();
        for n in 0..6 {
            p.push(&format!("{n}a|{n}b"), n as f64);
        }
        let lines = p.lines(6.0, halves);
        assert_eq!(lines.len(), 10);
        assert_eq!((lines[0].as_str(), lines[9].as_str()), ("1a", "5b"));
    }

    #[test]
    fn the_lines_go_down_the_view_two_to_a_chat_colour() {
        let colours: HashMap<String, Rgb> = (1..=5).map(|n| (format!("RSC_CW_CHAT_{n}"), [n, 0, 0])).collect();
        let lines: Vec<String> = (0..10).map(|n| n.to_string()).collect();
        let out = draws(&lines, &colours);
        assert_eq!(out.len(), 10);
        for (i, d) in out.iter().enumerate() {
            let Draw::Text { font, text, x, y, colour, .. } = d else { panic!("{d:?}") };
            assert_eq!((font.as_str(), text.as_str(), *x), ("OCRB12", lines[i].as_str(), 8.0));
            assert_eq!((*y, *colour), (8.0 + 17.0 * i as f32, [i as u8 / 2 + 1, 0, 0]));
        }
        assert!(draws(&lines, &HashMap::new()).is_empty());
    }
}
