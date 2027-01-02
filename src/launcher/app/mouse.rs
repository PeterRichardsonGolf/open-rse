//! The right stick's pointer in the launcher: its moves, buttons and edge scroll are given to egui as the mouse's own,
//! and its arrow is drawn here.

use eframe::egui::{self, Color32, Context, CursorIcon, Event, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Shape, Stroke, TouchPhase, Vec2};

use super::super::flow::Screen;
use super::super::ops_gear::Page;
use super::super::mouse;
use super::super::pad::Menu;
use super::Launcher;
use crate::pad::pointer::{Click, Ev};

/// The setting's name
pub(super) const CVAR: &str = "pad_pointer";

/// A list held against its edge scrolls as fast as the pad's own scroll: this many points a second of full push
const SCROLL_PER_SEC: f32 = 1800.0;

/// The arrow's height as a share of the window's
const ARROW: f32 = 1.0 / 30.0;

/// Whether the config file has the pointer on: unless it says not
pub(super) fn saved_on(config: &Result<std::path::PathBuf, String>) -> bool {
    crate::config::saved_value(config, CVAR).and_then(|v| crate::cvar::parse_bool(&v)) != Some(false)
}

impl Launcher {
    /// Before the pad is read: what its pointer goes over, from the frame last drawn. The PLAN tab keeps its own sticks
    pub(super) fn pointer_menu(&mut self, ctx: &Context) {
        let (ring, areas) = mouse::take(ctx);
        let on = self.pad_pointer && self.screen != Screen::Flow(Page::Plan);
        let r = ctx.content_rect();
        #[allow(unused_mut)]
        let mut origin = ring.map(|r| [r.center().x, r.center().y]);
        #[cfg(test)]
        if let Some(at) = self.pointer_from {
            origin = Some([at.x, at.y]);
        }
        self.pad.set_menu(on.then(|| Menu { screen: [r.min.x, r.min.y, r.width(), r.height()], origin, areas }));
    }

    /// After it is read: a pointer just hidden tells the pages where, so the ring comes back there
    pub(super) fn pointer_read(&mut self, ctx: &Context) {
        for ev in self.pad.take_pointer() {
            if let Ev::Hide([x, y]) = ev {
                mouse::hidden_at(ctx, Pos2::new(x, y));
            }
            self.pointer_queue.push(ev);
            ctx.request_repaint();
        }
    }

    /// The pointer's events put into the window's input as the mouse's. A mouse moved meanwhile wins
    pub(super) fn pointer_events(&mut self, input: &mut egui::RawInput) {
        self.pointer_injected = false;
        if input.events.iter().any(|e| matches!(e, Event::PointerMoved(_) | Event::PointerButton { .. })) {
            self.pad.mouse_moved();
            self.pointer_queue.extend(self.pad.take_pointer());
            self.pointer_queue.retain(|e| matches!(e, Ev::Button(_, false) | Ev::Hide(_)));
        }
        let mut events = Vec::new();
        for ev in self.pointer_queue.drain(..) {
            match ev {
                Ev::Move([x, y]) => {
                    self.pointer_pos = Pos2::new(x, y);
                    events.push(Event::PointerMoved(self.pointer_pos));
                }
                Ev::Button(click, pressed) => {
                    let button = if click == Click::Left { PointerButton::Primary } else { PointerButton::Secondary };
                    events.push(Event::PointerButton { pos: self.pointer_pos, button, pressed, modifiers: Modifiers::NONE });
                    self.pointer_injected = true;
                }
                Ev::Scroll(_, seconds) => {
                    let delta = Vec2::new(0.0, -seconds * SCROLL_PER_SEC);
                    events.push(Event::MouseWheel { unit: MouseWheelUnit::Point, delta, modifiers: Modifiers::NONE, phase: TouchPhase::Move, source: MouseWheelSource::Wheel });
                    self.pointer_injected = true;
                }
                Ev::Hide(_) => events.push(Event::PointerGone),
            }
        }
        // Ahead of the window's own: the mouse's place stands
        events.append(&mut input.events);
        input.events = events;
    }

    /// The window's events that are its own, for telling the device used last: not the pointer's
    pub(super) fn own_events(&self, events: &[Event]) -> Vec<Event> {
        events.iter().filter(|e| !self.pointer_injected || !matches!(e, Event::PointerButton { .. } | Event::MouseWheel { .. })).cloned().collect()
    }

    /// The pointer's arrow over everything, and no other on screen
    pub(super) fn pointer_draw(&self, ctx: &Context) {
        let Some([x, y]) = self.pad.pointer_at() else { return };
        let h = ctx.content_rect().height() * ARROW;
        let at = Pos2::new(x, y);
        // The tip, down the left side, the notch, the tail and the right corner
        let points = [(0.0, 0.0), (0.0, 0.85), (0.22, 0.65), (0.38, 1.0), (0.52, 0.93), (0.36, 0.60), (0.62, 0.60)];
        let points: Vec<Pos2> = points.iter().map(|&(px, py)| at + Vec2::new(px, py) * h).collect();
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("pad-pointer")));
        // The notched shape is not convex: two halves, then its line round them
        for half in [&[0, 1, 2, 5, 6][..], &[2, 3, 4, 5][..]] {
            painter.add(Shape::convex_polygon(half.iter().map(|&k| points[k]).collect(), Color32::WHITE, Stroke::NONE));
        }
        painter.add(Shape::closed_line(points, Stroke::new(1.5, Color32::BLACK)));
        ctx.set_cursor_icon(CursorIcon::None);
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    use super::super::super::flow::{self, Screen};
    use super::super::super::pad::Device;
    use super::super::super::settings;
    use super::super::tests::{home_launcher, launcher};
    use super::super::Launcher;
    use crate::pad::{Btn, PadState};

    /// One frame of the window as eframe runs it: the pointer's events put into the input, then the frame, with `pad`
    /// read from the device
    fn frame(l: &mut Launcher, ctx: &egui::Context, events: Vec<egui::Event>, pad: PadState) -> egui::FullOutput {
        use eframe::App;
        let mut input = egui::RawInput { events, focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        l.raw_input_hook(ctx, &mut input);
        l.scripted_state = Some(pad);
        ctx.run_ui(input, |ui| l.frame(ui, None))
    }

    /// A pad read at tenths of a second
    struct Pad(f64);

    impl Pad {
        fn read(&mut self, s: PadState) -> PadState {
            self.0 += 0.1;
            PadState { now: self.0, ..s }
        }
    }

    fn stick(rx: f32, ry: f32) -> PadState {
        PadState { rx, ry, ..PadState::default() }
    }

    fn rest() -> PadState {
        PadState::default()
    }

    fn triggers(lt: f32, rt: f32) -> PadState {
        PadState { lt, rt, ..PadState::default() }
    }

    /// The window on the OPTIONS group of the setting `key`, two frames in, so there is a ring
    fn options(dir: &std::path::Path, key: &str) -> (Launcher, egui::Context, Pad) {
        let mut l = home_launcher(dir);
        let group = (0..settings::GROUPS.len()).find(|g| l.setting_rows(*g).iter().any(|r| r.key == key)).unwrap_or(flow::FIRST_GROUP);
        l.open_screen(Screen::Options(group));
        let ctx = egui::Context::default();
        let mut pad = Pad(0.0);
        for _ in 0..3 {
            frame(&mut l, &ctx, Vec::new(), pad.read(rest()));
        }
        (l, ctx, pad)
    }

    fn down(ctx: &egui::Context) -> (bool, bool, Option<egui::Pos2>) {
        ctx.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down(), i.pointer.latest_pos()))
    }

    #[test]
    fn the_stick_moves_the_windows_pointer_and_rt_presses_drags_and_lets_go() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx, mut pad) = options(dir.path(), "fullscreen");
        frame(&mut l, &ctx, Vec::new(), pad.read(stick(1.0, 0.0)));
        let out = frame(&mut l, &ctx, Vec::new(), pad.read(stick(1.0, 0.0)));
        let first = down(&ctx).2.expect("the window has a pointer");
        assert_eq!(out.platform_output.cursor_icon, egui::CursorIcon::None, "one arrow, ours");
        frame(&mut l, &ctx, Vec::new(), pad.read(rest()));
        let still = down(&ctx).2.unwrap();
        assert!(still.x > first.x && still.y == first.y, "{first:?} {still:?}");
        frame(&mut l, &ctx, Vec::new(), pad.read(triggers(0.0, 1.0)));
        frame(&mut l, &ctx, Vec::new(), pad.read(triggers(0.0, 1.0)));
        assert!(down(&ctx).0, "RT held is the left button held");
        frame(&mut l, &ctx, Vec::new(), pad.read(PadState { rt: 1.0, ry: 1.0, ..rest() }));
        frame(&mut l, &ctx, Vec::new(), pad.read(triggers(0.0, 1.0)));
        let (held, _, at) = down(&ctx);
        assert!(held && at.unwrap().y > still.y, "a drag");
        frame(&mut l, &ctx, Vec::new(), pad.read(rest()));
        frame(&mut l, &ctx, Vec::new(), pad.read(rest()));
        assert!(!down(&ctx).0);
        frame(&mut l, &ctx, Vec::new(), pad.read(triggers(1.0, 0.0)));
        frame(&mut l, &ctx, Vec::new(), pad.read(triggers(1.0, 0.0)));
        assert!(down(&ctx).1, "LT is the right button");
        assert!(l.device == Device::Pad, "the prompts stay the pad's");
    }

    #[test]
    fn a_click_with_rt_does_what_the_mouses_does() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx, mut pad) = options(dir.path(), "watch_default");
        // The switch is at the row's right end: the row's own click only takes the ring
        let was = l.options.watch_default;
        let parts = l.opage.controls[l.setting_rows(match l.screen { Screen::Options(g) => g, _ => 0 }).iter().position(|r| r.key == "watch_default").unwrap()].clone();
        let other = parts.iter().find(|p| p.1 == settings::Value::Bool(!was)).expect("the other value").0;
        l.pointer_from = Some(other.center());
        for s in [stick(0.16, 0.0), rest(), triggers(0.0, 1.0), rest(), rest(), rest()] {
            frame(&mut l, &ctx, Vec::new(), pad.read(s));
        }
        assert_eq!(l.options.watch_default, !was);
    }

    #[test]
    fn lt_and_rt_keep_their_page_jobs_until_the_pointer_shows_and_again_once_it_is_hidden() {
        use super::super::super::focus::{Action, Dir};
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx, mut pad) = options(dir.path(), "fullscreen");
        let jobs = |l: &Launcher| l.pad_acts.iter().filter(|a| matches!(a, Action::LT | Action::RT)).count();
        frame(&mut l, &ctx, Vec::new(), pad.read(triggers(1.0, 0.0)));
        assert_eq!(jobs(&l), 1, "hidden: LT is the page's");
        frame(&mut l, &ctx, Vec::new(), pad.read(rest()));
        frame(&mut l, &ctx, Vec::new(), pad.read(stick(1.0, 0.0)));
        frame(&mut l, &ctx, Vec::new(), pad.read(triggers(1.0, 0.0)));
        assert_eq!(jobs(&l), 0, "shown: LT is the right button");
        frame(&mut l, &ctx, Vec::new(), pad.read(rest()));
        let dpad = PadState { buttons: Btn::DDown.bit(), ..rest() };
        frame(&mut l, &ctx, Vec::new(), pad.read(dpad));
        assert_eq!(l.pad.pointer_at(), None);
        let out = frame(&mut l, &ctx, Vec::new(), pad.read(rest()));
        assert!(l.pad_acts.contains(&Action::Move(Dir::Down)), "the press still moves the ring, a frame on: {:?}", l.pad_acts);
        assert_ne!(out.platform_output.cursor_icon, egui::CursorIcon::None);
        frame(&mut l, &ctx, Vec::new(), pad.read(triggers(0.0, 1.0)));
        assert_eq!(jobs(&l), 1, "hidden again: RT is the page's");
    }

    #[test]
    fn the_ring_comes_back_on_the_row_last_under_the_pointer() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx, mut pad) = options(dir.path(), "fullscreen");
        let at = 2;
        let r = l.opage.row_rects[at];
        assert!(r.is_positive() && l.opage.row != at, "the ring starts elsewhere");
        l.pointer_from = Some(r.left_center() + egui::vec2(20.0, 0.0));
        for s in [stick(0.16, 0.0), rest()] {
            frame(&mut l, &ctx, Vec::new(), pad.read(s));
        }
        assert_ne!(l.opage.row, at, "the pointer alone moves no ring");
        for s in [PadState { buttons: Btn::North.bit(), ..rest() }, rest()] {
            frame(&mut l, &ctx, Vec::new(), pad.read(s));
        }
        assert_eq!(l.opage.row, at);
    }

    #[test]
    fn a_mouse_moved_takes_over() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, ctx, mut pad) = options(dir.path(), "fullscreen");
        frame(&mut l, &ctx, Vec::new(), pad.read(stick(1.0, 0.0)));
        frame(&mut l, &ctx, Vec::new(), pad.read(rest()));
        assert!(l.pad.pointer_at().is_some());
        let mouse = egui::pos2(40.0, 40.0);
        let out = frame(&mut l, &ctx, vec![egui::Event::PointerMoved(mouse)], pad.read(rest()));
        assert_eq!(l.pad.pointer_at(), None);
        assert_eq!(down(&ctx).2, Some(mouse), "the mouse's place stands");
        assert_ne!(out.platform_output.cursor_icon, egui::CursorIcon::None);
    }

    #[test]
    fn with_the_setting_off_the_stick_scrolls_and_turns_as_before() {
        use super::super::super::focus::Action;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("scratch")).unwrap();
        std::fs::write(dir.path().join("scratch/rr.cfg"), "pad_pointer 0\n").unwrap();
        let (mut l, ctx, mut pad) = options(dir.path(), "fullscreen");
        frame(&mut l, &ctx, Vec::new(), pad.read(stick(0.0, 0.9)));
        assert!(l.pad_acts.iter().any(|a| matches!(a, Action::Scroll(_))), "{:?}", l.pad_acts);
        assert_eq!(l.pad.pointer_at(), None);
    }

    #[test]
    fn the_plan_tab_keeps_its_own_sticks() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = launcher(dir.path());
        l.open_screen(Screen::Flow(super::super::super::ops_gear::Page::Plan));
        assert!(l.screen == Screen::Flow(super::super::super::ops_gear::Page::Plan));
        let ctx = egui::Context::default();
        let mut pad = Pad(0.0);
        for _ in 0..3 {
            frame(&mut l, &ctx, Vec::new(), pad.read(stick(1.0, 0.0)));
        }
        assert_eq!(l.pad.pointer_at(), None);
    }
}
