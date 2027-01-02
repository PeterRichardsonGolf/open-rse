//! CUSTOM MISSION's own page: the choices it opens with and keeps, the mission type's voice, the
//! level's pictures taking turns, and the most terrorists the level takes.

use super::campaign_ui::{self, Pictures};
use super::content::{mission_types, DIFFICULTIES};
use super::{Cvar, Effect, Shell, TERRORISTS};

/// The voice that names each mission type, by the type's file extension
pub(super) const TYPE_VOICES: [(&str, &str); 6] = [("asl", "na_aslt"), ("lwf", "na_lnwlf"), ("tht", "na_thunt"), ("hrc", "na_hstrc"), ("def", "na_dfnd"), ("rcn", "na_recon")];

const SCREEN: &str = "custom_mission";

impl Shell {
    /// The page opens: with the choices the game came back with, else those kept from last time,
    /// else those it was left with
    pub(super) fn cm_opened(&mut self) {
        match self.cm_back.take() {
            Some([kind, level, difficulty, terrorists]) => {
                (self.cm_type, self.cm_level, self.cm_difficulty) = (kind.min(mission_types().len().saturating_sub(1)), level, difficulty.min(2));
                self.terrorists = terrorists as u32;
            }
            None => self.cm_load_choices(),
        }
        self.locks_opened();
        self.cm_bring_down();
        self.cm_say_type();
        self.keep_selection_visible();
        self.cm_pictures = Pictures::default();
        self.cm_pictures.wait(self.time);
        self.cm_new_pictures();
    }

    /// The type's name, spoken (it stops the voice that plays)
    pub(super) fn cm_say_type(&mut self) {
        let types = mission_types();
        let voice = types.get(self.cm_type).and_then(|t| TYPE_VOICES.iter().find(|(ext, _)| *ext == t.ext));
        if let Some((_, file)) = voice {
            self.effects.push(Effect::Voice(Some(format!("english/{file}.wav"))));
        }
    }

    /// The level picked puts one of its briefing's pictures up at once
    pub(super) fn cm_new_pictures(&mut self) {
        let level = self.content.levels.get(self.cm_type).and_then(|l| l.get(self.cm_level));
        let brief = level.and_then(|e| super::content::brief_file(&self.assets.dp, &e.mission));
        let brief = brief.as_deref().and_then(std::path::Path::file_name).map(|n| n.to_string_lossy().into_owned());
        let mut names = brief.map(|n| campaign_ui::briefing_pictures(&self.assets, &n)).unwrap_or_default();
        if names.is_empty() {
            names.push("empty_picture".to_string());
        }
        self.cm_pictures.pick(names, self.time);
    }

    pub(super) fn cm_tick(&mut self) {
        if self.screen == SCREEN {
            self.cm_pictures.advance(self.time);
        }
    }

    /// The picked level's mission file, as the lists of limits name it
    fn cm_file(&self) -> Option<String> {
        let level = self.content.levels.get(self.cm_type)?.get(self.cm_level)?;
        let base = crate::mission::typed_name(&level.mission).map_or(level.mission.as_str(), |(stem, _)| stem);
        Some(format!("{base}.{}", mission_types().get(self.cm_type)?.ext))
    }

    /// The most the terrorists' stepper goes to: the original's 30, or what the level's own line in
    /// MaxTerrorists.txt lowers it to; with our `hunt_uncapped` setting on, `mission::HUNT_MOST`
    pub fn most_terrorists(&self) -> u32 {
        if matches!(self.cvars.get("hunt_uncapped"), Some(Cvar::Bool(true))) {
            return crate::mission::HUNT_MOST as u32;
        }
        let caps = self.cm_caps.get_or_init(|| crate::custom_levels::Caps::load(&self.assets.dp));
        self.cm_file().map_or(TERRORISTS.1, |f| caps.terrorists(&f, TERRORISTS.1).max(TERRORISTS.0))
    }

    /// A chosen number above the level's most is brought down to it
    pub(super) fn cm_bring_down(&mut self) {
        self.terrorists = self.terrorists.clamp(TERRORISTS.0, self.most_terrorists());
    }

    /// Keeps the page's choices for the next time it opens
    pub fn keep_custom_choices(&self) {
        let Some(path) = &self.cm_store else { return };
        let types = mission_types();
        let kind = types.get(self.cm_type).map_or("", |t| &t.key);
        let level = self.content.levels.get(self.cm_type).and_then(|l| l.get(self.cm_level)).map(|e| file_name(&e.mission)).unwrap_or_default();
        let difficulty = DIFFICULTIES.get(self.cm_difficulty).map_or("", |d| d.0);
        let text = format!("type={kind}\nlevel={level}\ndifficulty={difficulty}\nterrorists={}\n", self.terrorists);
        // Written beside the old file, then put in its place: a write cut short leaves the old one
        let beside = path.with_extension("new");
        let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&beside, text)).and_then(|()| std::fs::rename(&beside, path));
        if let Err(e) = written {
            eprintln!("custom mission: could not keep the choices: {e}");
        }
    }

    /// The choices of last time, when all four are kept; a word not in its list gives the first
    /// row. The level is its mission file's name (its title, in a file written before)
    fn cm_load_choices(&mut self) {
        let Some(text) = self.cm_store.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) else { return };
        let word = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).filter(|w| !w.is_empty());
        let (Some(kind), Some(level), Some(difficulty), Some(Ok(terrorists))) = (word("type"), word("level"), word("difficulty"), word("terrorists").map(str::parse)) else { return };
        self.cm_type = mission_types().iter().position(|t| t.key == kind).unwrap_or(0);
        let levels = self.content.levels.get(self.cm_type).map_or(&[][..], Vec::as_slice);
        let by_file = levels.iter().position(|e| file_name(&e.mission).eq_ignore_ascii_case(level));
        self.cm_level = by_file.or_else(|| levels.iter().position(|e| e.name == level)).unwrap_or(0);
        self.cm_difficulty = DIFFICULTIES.iter().position(|d| d.0 == difficulty).unwrap_or(0);
        self.terrorists = terrorists;
    }
}

/// A mission's file name, without its folders
fn file_name(mission: &str) -> &str {
    mission.rsplit(['/', '\\']).next().unwrap_or(mission)
}
