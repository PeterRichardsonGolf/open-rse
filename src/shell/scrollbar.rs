//! The scroll bar every shell list and text box shares: an up arrow, a down arrow and a thumb
//! (three art files, four frames each), as the original's list builds it.

use super::{contains, Draw, Kind, Shell, Widget};

/// What a bar scrolls: the first row of one list or box
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    /// A list or text box of the screen, by its place in the active widgets (first row kept in `scroll`)
    Row(usize),
    /// The long message of a prompt
    Prompt,
    /// The briefing and intel pages' objectives box and text box
    BriefObj,
    BriefText,
    /// The roster page's history box
    History,
    /// The EXECUTE page's objectives box
    ExecObj,
    /// The kit page's description pane
    KitDesc,
}

/// The part of a bar a point is on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Up,
    Down,
    Thumb,
    TrackAbove,
    TrackBelow,
}

/// A bar's press: which part, when it began and whether it has repeated
#[derive(Clone, Debug)]
pub(super) struct Use {
    pub key: Key,
    pub part: Part,
    pub since: f32,
    pub repeated: bool,
    pub start: usize,
    pub inside: bool,
}

/// One bar: its place, its art and what it scrolls
#[derive(Clone, Debug)]
pub(super) struct Spec {
    pub key: Key,
    /// The bar's rectangle on the grid
    pub bar: [f32; 4],
    /// The list or box it scrolls, its bar taken in
    pub area: [f32; 4],
    pub names: [String; 3],
    /// Heights of one frame of the up arrow, the down arrow and the thumb
    pub up: f32,
    pub down: f32,
    pub thumb: f32,
    /// The first row shown, the farthest it goes, and the rows a page holds
    pub top: usize,
    pub max: usize,
    pub page: usize,
}

impl Spec {
    /// The thumb's top within the bar for a value: it sits in the slots between the arrows
    fn slot(&self) -> i32 {
        (self.bar[3] - self.up - self.down - self.thumb).max(0.0) as i32
    }

    pub fn thumb_top(&self, value: usize) -> f32 {
        self.up + (self.slot() * value.min(self.max) as i32 / self.max.max(1) as i32) as f32
    }

    /// The part under a point, with the thumb at `thumb_top` within the bar
    pub fn hit(&self, p: [f32; 2], thumb_top: f32) -> Option<Part> {
        if !contains(self.bar, p) {
            return None;
        }
        let y = p[1] - self.bar[1];
        Some(if y < self.up {
            Part::Up
        } else if y >= self.bar[3] - self.down {
            Part::Down
        } else if y < thumb_top {
            Part::TrackAbove
        } else if y >= thumb_top + self.thumb {
            Part::TrackBelow
        } else {
            Part::Thumb
        })
    }

    /// The row a thumb dragged to the pointer's height `y` (within the bar) stands for
    pub fn drag_value(&self, y: f32) -> usize {
        let top = (y as i32) - (self.thumb as i32) / 2 - self.up as i32;
        let span = self.slot() - 1;
        if top <= 0 || span <= 0 {
            return 0;
        }
        ((top * (self.max as i32 + 1)) / span).min(self.max as i32) as usize
    }

    fn arrow(&self, part: Part) -> [f32; 4] {
        match part {
            Part::Up => [self.bar[0], self.bar[1], self.bar[2], self.up],
            _ => [self.bar[0], self.bar[1] + self.bar[3] - self.down, self.bar[2], self.down],
        }
    }
}

impl Shell {
    /// The spec of a bar from its widget's rectangle and art; None when the widget has none
    pub(super) fn bar_spec(&self, key: Key, w: &Widget, top: usize, max: usize, page: usize) -> Option<Spec> {
        let [sx, sy, sw, sh] = <[i64; 4]>::try_from(w.list_scrollbar_rect.as_slice()).ok()?;
        let [up, down, thumb] = <[String; 3]>::try_from(w.list_scroll_bitmaps.clone()).ok()?;
        // The bar is as wide as its up arrow's frame; the box's own number when that art is missing
        let width = self.assets.bitmap_size(&up).map_or(sw as f32, |(bw, _)| bw as f32);
        let (uh, dh, th) = (self.scroll_arrow_h(&up), self.scroll_arrow_h(&down), self.scroll_arrow_h(&thumb));
        let area = [w.x as f32, w.y as f32, (w.w as f32).max(sx as f32 + width), (w.h as f32).max(sy as f32 + sh as f32)];
        Some(Spec { key, bar: [w.x as f32 + sx as f32, w.y as f32 + sy as f32, width, sh as f32], area, names: [up, down, thumb], up: uh, down: dh, thumb: th, top: top.min(max), max, page: page.max(1) })
    }

    /// The rows a list or text box has, the rows it shows and where it is scrolled to, with the
    /// key of the thing that holds its first row
    fn list_extent(&self, i: usize, w: &Widget) -> Option<(Key, usize, usize, usize)> {
        let kept = self.scroll.get(&(self.scroll_screen(), i)).copied().unwrap_or(0);
        if self.screen == "planning_kit" && matches!(w.id, 12 | 16) {
            let want = if self.kit_open.as_ref()?.slot.is_uniform() { 16 } else { 12 };
            if w.id != want {
                return None;
            }
            let rows = self.kit_description_rows_total();
            return Some((Key::KitDesc, rows.0, rows.1, self.kit_open.as_ref().map_or(0, |o| o.desc_top)));
        }
        if w.list_highlight.is_some() {
            return Some((Key::Row(i), self.list_len(i), self.list_visible(w), kept));
        }
        if self.screen == "results" {
            let d = self.debrief.as_ref()?;
            let font = w.font.as_deref().unwrap_or("OCRB10");
            let h = self.assets.text_height(font).max(1.0);
            return Some((Key::Row(i), d.objectives.len(), (w.h.max(1) as f32 / h).floor() as usize, kept));
        }
        let (lines, visible) = self.text_list_extent(w)?;
        match self.prompt.as_ref().filter(|p| p.widgets.get(i).is_some_and(|pw| pw.id == w.id && pw.x == w.x && pw.y == w.y)) {
            Some(p) => Some((Key::Prompt, lines, visible, p.scroll)),
            None => Some((Key::Row(i), lines, visible, kept)),
        }
    }

    /// The lines of a text list and the lines its area shows
    pub(super) fn text_list_extent(&self, w: &Widget) -> Option<(usize, usize)> {
        let k = w.text_key.as_deref()?;
        let font = w.font.as_deref().unwrap_or("OCRB10");
        let width = w.list_area.first().copied().unwrap_or(w.w as i64) as f32;
        let area_h = w.list_area.get(1).copied().filter(|&v| v > 0).unwrap_or(w.h as i64) as f32;
        let inset_y = w.list_text_inset.get(1).copied().unwrap_or(0) as f32;
        let h = self.assets.text_height(font).max(1.0);
        let said = k.strip_prefix('@').map_or_else(|| self.tables.text(k), str::to_string);
        let lines = self.list_lines(w, font, &said, width).len();
        let visible = if area_h > 0.0 { ((area_h - inset_y).max(h) / h).floor().max(1.0) as usize } else { lines.max(1) };
        Some((lines, visible))
    }

    /// The bar of the list at `i` of the active widgets when its rows do not all fit
    pub(super) fn list_bar(&self, i: usize, w: &Widget) -> Option<Spec> {
        if w.kind != Kind::List {
            return None;
        }
        let (key, total, shown, top) = self.list_extent(i, w)?;
        let max = total.saturating_sub(shown);
        (max > 0).then(|| self.bar_spec(key, w, top, max, shown)).flatten()
    }

    /// Every bar on show: the active widgets' lists and the pages' own boxes
    pub(super) fn bar_specs(&self) -> Vec<Spec> {
        if self.message.is_some() || self.options.as_ref().is_some_and(|o| o.open.is_some()) || self.plan_win_open() {
            return Vec::new();
        }
        let mut specs: Vec<Spec> = self.widgets().iter().enumerate().filter(|(_, w)| self.visible(w)).filter_map(|(i, w)| self.list_bar(i, w)).collect();
        if self.options.is_none() && self.prompt.is_none() && self.choice.is_none() {
            specs.extend(self.brief_bars());
            specs.extend(self.history_bar());
            specs.extend(self.exec_bar());
        }
        specs
    }

    fn bar_of_key(&self, key: Key) -> Option<Spec> {
        self.bar_specs().into_iter().find(|s| s.key == key)
    }

    /// Where the thumb sits: where a drag left it while the row is the one it set, else its place for the row
    fn bar_thumb_top(&self, s: &Spec) -> f32 {
        match &self.bar_thumb {
            Some((screen, key, value, y)) if *screen == self.screen && *key == s.key && *value == s.top => *y,
            _ => s.thumb_top(s.top),
        }
    }

    /// Set the first row of what a bar scrolls
    pub(super) fn bar_set(&mut self, key: Key, v: usize) {
        match key {
            Key::Row(i) => {
                let k = (self.scroll_screen(), i);
                self.scroll.insert(k, v);
            }
            Key::Prompt => {
                if let Some(p) = self.prompt.as_mut() {
                    p.scroll = v;
                }
            }
            Key::KitDesc => {
                if let Some(o) = self.kit_open.as_mut() {
                    o.desc_top = v;
                }
            }
            Key::BriefObj => self.brief.obj_top = v,
            Key::BriefText => self.brief.text_top = v,
            Key::ExecObj => self.exec_top = v,
            Key::History => self.roster_top = (self.roster_sel, self.roster_tab, v),
        }
    }

    pub(super) fn bar_step(&mut self, s: &Spec, by: i32) {
        let v = (s.top as i32 + by).clamp(0, s.max as i32) as usize;
        self.bar_set(s.key, v);
    }

    /// A press on a bar: an arrow, the thumb or the track. Rows under it are not picked.
    pub(super) fn bar_press(&mut self) -> bool {
        for s in self.bar_specs() {
            let Some(part) = s.hit(self.pointer, self.bar_thumb_top(&s)) else { continue };
            if let Key::Row(i) = s.key {
                self.focus = Some(i);
            }
            self.bar_use = Some(Use { key: s.key, part, since: self.time, repeated: false, start: s.top, inside: true });
            return true;
        }
        false
    }

    /// The release of a bar's press
    pub(super) fn bar_release(&mut self) -> bool {
        let Some(u) = self.bar_use.take() else { return false };
        let Some(s) = self.bar_of_key(u.key) else { return true };
        let now = s.hit(self.pointer, self.bar_thumb_top(&s));
        match u.part {
            Part::Up | Part::Down if now == Some(u.part) && !u.repeated => self.bar_step(&s, if u.part == Part::Up { -1 } else { 1 }),
            Part::TrackAbove | Part::TrackBelow if now == Some(Part::TrackAbove) => self.bar_step(&s, -(s.page as i32)),
            Part::TrackAbove | Part::TrackBelow if now == Some(Part::TrackBelow) => self.bar_step(&s, s.page as i32),
            _ => {}
        }
        true
    }

    /// The pointer moves while a thumb is held: the row follows it inside the bar, and snaps
    /// back to where the drag began outside it. True while a thumb is held.
    pub(super) fn bar_drag(&mut self) -> bool {
        let Some(u) = self.bar_use.clone().filter(|u| u.part == Part::Thumb) else { return false };
        let Some(s) = self.bar_of_key(u.key) else { return true };
        let inside = contains(s.bar, self.pointer);
        if inside {
            let y = self.pointer[1] - s.bar[1];
            let v = s.drag_value(y);
            self.bar_set(s.key, v);
            let place = (y - s.thumb / 2.0).clamp(s.up, (s.bar[3] - s.down - s.thumb).max(s.up));
            self.bar_thumb = Some((self.screen.clone(), s.key, v, place));
        } else {
            self.bar_set(s.key, u.start);
            self.bar_thumb = None;
        }
        if let Some(m) = self.bar_use.as_mut() {
            m.inside = inside;
        }
        true
    }

    /// A held arrow repeats a row each time the hold passes the repeat time, while the pointer is on it
    pub(super) fn bar_tick(&mut self) {
        let Some(u) = self.bar_use.clone().filter(|u| matches!(u.part, Part::Up | Part::Down)) else { return };
        if self.time - u.since <= super::scrollbar::REPEAT {
            return;
        }
        let Some(s) = self.bar_of_key(u.key) else { return };
        if s.hit(self.pointer, self.bar_thumb_top(&s)) != Some(u.part) {
            return;
        }
        self.bar_step(&s, if u.part == Part::Up { -1 } else { 1 });
        if let Some(m) = self.bar_use.as_mut() {
            m.since = self.time;
            m.repeated = true;
        }
    }

    /// Draw a bar: arrows at its ends, the thumb between. Frames: 0 at rest, 2 under the
    /// pointer, 1 pressed with the pointer on it.
    pub(super) fn draw_scrollbar(&self, out: &mut Vec<Draw>, s: &Spec) {
        let held = self.bar_use.as_ref().filter(|u| u.key == s.key);
        let arrow = |part: Part| {
            if held.is_some_and(|u| u.part == part) && contains(s.arrow(part), self.pointer) {
                1
            } else if contains(s.arrow(part), self.pointer) {
                2
            } else {
                0
            }
        };
        let [bx, by, _, bh] = s.bar;
        self.bitmap(out, &s.names[0], arrow(Part::Up), 4, bx, by);
        self.bitmap(out, &s.names[1], arrow(Part::Down), 4, bx, by + bh - s.down);
        let top = self.bar_thumb_top(s);
        let rect = [bx, by + top, s.bar[2], s.thumb];
        let frame = match held.filter(|u| u.part == Part::Thumb) {
            Some(u) => u32::from(u.inside),
            None if contains(rect, self.pointer) => 2,
            None => 0,
        };
        self.bitmap(out, &s.names[2], frame, 4, bx, by + top);
    }
}

/// The wait before a held arrow takes its next row, in seconds: 70 milliseconds
pub(super) const REPEAT: f32 = 70.0 / 1000.0;
