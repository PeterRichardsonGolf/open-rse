//! The screen shown while the planning pages are built: the pages' frame, the logo, the
//! mission's name, place, date and time, lamps, and a word for how far the work is.

use super::plan_pages::briefing_keys;
use super::{Draw, Shell};

pub type LoadScreen = Box<dyn FnMut(&Shell, Option<&[Draw]>)>;

/// Each still picture and where it stands, under the lines
const PICTURES: [(&str, f32, f32); 12] = [
    ("pda_top", 0.0, 0.0),
    ("pda_btm", 0.0, 420.0),
    ("pda_left", 0.0, 37.0),
    ("pda_right", 620.0, 37.0),
    ("planning_load_rblogo", 54.0, 136.0),
    ("planning_load_textbg", 251.0, 160.0),
    ("planning_load_textbg", 251.0, 190.0),
    ("planning_load_textbg", 251.0, 220.0),
    ("planning_load_textbg", 251.0, 250.0),
    ("planning_load_optional_end", 574.0, 190.0),
    ("planning_load_optional_end", 574.0, 220.0),
    ("planning_load_optional_end", 574.0, 250.0),
];
/// The four headings, their left edge, the first one's middle and the step down to the next
const HEADINGS: [&str; 4] = ["PMPW_LOADING_1", "PMPW_LOADING_2", "PMPW_LOADING_3", "PMPW_LOADING_4"];
const HEADING_X: f32 = 256.0;
const HEADING_Y: f32 = 168.0;
const HEADING_STEP: f32 = 30.0;
/// The values' left edge, their width and their middles
const VALUE_X: f32 = 351.0;
const VALUE_W: f32 = 220.0;
const VALUE_Y: [f32; 4] = [171.0, 201.0, 231.0, 261.0];
/// The three lamps that change: where each stands, the draw it must beat (of 0 to 100), its frame past it and below
const LAMPS: [(f32, u32, u32, u32); 3] = [(240.0, 50, 5, 4), (310.0, 90, 1, 0), (378.0, 75, 3, 2)];
const LAMP_Y: f32 = 21.0;
const LAMP_FRAMES: u32 = 6;
/// The seven lamps that stay: the first one's left edge, the step to the next, their row and frame
const DOTS: u32 = 7;
const DOT_X: f32 = 253.0;
const DOT_STEP: f32 = 20.0;
const DOT_Y: f32 = 454.0;
const DOT_FRAME: u32 = 2;
const DOT_FRAMES: u32 = 4;
/// The word's picture, and the middle of the word on it
const TITLE_AT: [f32; 2] = [248.0, 430.0];
const TITLE_FRAME: u32 = 1;
const TITLE_FRAMES: u32 = 2;
const WORD_AT: [f32; 2] = [320.0, 441.0];

impl Shell {
    /// The mission's name and its briefing's place, date and time, in capitals
    pub(super) fn planning_load_texts(&self, mission: &str) -> [String; 4] {
        let text = self.brief_of(mission).and_then(|f| std::fs::read(f).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let keys = briefing_keys(&text);
        std::array::from_fn(|k| keys.get(k).map(|key| self.tables.text(key).to_uppercase()).unwrap_or_default())
    }

    /// The screen with `word` for how far the work is, the lamps as the draw `r` (0 to 100) has them.
    /// A picture the game does not have is left out
    pub(super) fn planning_load_draws(&self, word: &str, r: u32, texts: &[String; 4]) -> Vec<Draw> {
        let mut out = Vec::new();
        let mut picture = |out: &mut Vec<Draw>, name: &str, frame: u32, frames: u32, x: f32, y: f32| {
            if self.assets.bitmap_size(name).is_some() {
                self.bitmap(out, name, frame, frames, x, y);
            }
        };
        for (name, x, y) in PICTURES {
            picture(&mut out, name, 0, 1, x, y);
        }
        for (x, over, high, low) in LAMPS {
            picture(&mut out, "planning_load_lights", if r > over { high } else { low }, LAMP_FRAMES, x, LAMP_Y);
        }
        for i in 0..DOTS {
            picture(&mut out, "pmw_screenlight", DOT_FRAME, DOT_FRAMES, DOT_X + DOT_STEP * i as f32, DOT_Y);
        }
        picture(&mut out, "pmw_titletbb", TITLE_FRAME, TITLE_FRAMES, TITLE_AT[0], TITLE_AT[1]);
        let heading = self.tables.colour(Some("RSC_LOADING_HEADERS"));
        let h = self.assets.text_height("OCRB10");
        for (i, key) in HEADINGS.iter().enumerate() {
            let y = HEADING_Y + HEADING_STEP * i as f32 - (h / 2.0).trunc();
            self.text(&mut out, "OCRB10", None, &self.tables.text(key), HEADING_X, y, heading);
        }
        let value = self.tables.colour(Some("RSC_LOADING_TEXT"));
        let h = self.assets.text_height("OCRB16_A");
        for (text, middle) in texts.iter().zip(VALUE_Y) {
            let said = self.fitted("OCRB16_A", text, VALUE_W);
            self.text(&mut out, "OCRB16_A", None, &said, VALUE_X, middle - (h / 2.0).trunc(), value);
        }
        let said = self.tables.text(word);
        let (w, h) = (self.assets.text_width("IMPACT14_A", None, &said), self.assets.text_height("IMPACT14_A"));
        let colour = self.tables.colour(Some("RSC_PLANNING_TITLE_TEXT_RED"));
        self.text(&mut out, "IMPACT14_A", None, &said, WORD_AT[0] - (w / 2.0).trunc(), WORD_AT[1] - (h / 2.0).trunc(), colour);
        out
    }

    /// Puts the screen on the display, while there is one to put it on. The work it stands for is
    /// not held up for it
    pub(super) fn show_loading(&mut self, word: &str, texts: &[String; 4]) {
        let Some(mut show) = self.load_screen.take() else { return };
        let r = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| (d.as_millis() % 101) as u32);
        let draws = self.planning_load_draws(word, r, texts);
        show(self, Some(&draws));
        self.load_screen = Some(show);
    }

    /// The pages are up: what the screen was drawn with is let go of
    pub(super) fn end_loading(&mut self) {
        let Some(mut show) = self.load_screen.take() else { return };
        show(self, None);
        self.load_screen = Some(show);
    }
}
