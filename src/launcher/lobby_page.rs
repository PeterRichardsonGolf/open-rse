//! The PLAYERS page drawn: the players' places on this PC with each man's kit, what is being played, and the last row
//! with PLAY. What it shows and what a press does are `lobby`'s; where things are is `lobby_layout`'s.
//! par+: splitscreen

use std::rc::Rc;

use eframe::egui::{self, Align, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind};

use super::draw::{Cx, Ink};
use super::focus::{Action, Dir};
use super::lobby::{Foot, Page as Players, Seat, note, seats, spaced};
use super::lobby_layout::{FootWords, Lobby as Lay, Place, detail, large, lobby, text};
use super::ops_gear::{OpsGear, Out, Page};
use super::ops_layout as ol;
use super::prompts::{self, Glyphs, Set};
use super::tokens::{ACCENT, BG, BODY, DIM, EMPTY_EDGE, HOVER, LINE, ON_ACCENT, PANEL, RADIUS, RAISED, SELECTED, TEXT};
use super::widgets::{self, WellPicture};
use super::{gear_model, roster_model, uniform};
use crate::net::party::Kind;
use crate::net::seats::Backup;
use crate::plan::Member;
use crate::shell::kit_page;
use crate::shell::roster_page as rp;

/// How strongly the next player's man shows before anyone has joined, as a man AUTO proposes; a lost player's too
const FAINT: f32 = 0.55;
/// A prompt's height in a place and in the last row, and the one in JOIN, in units
const PROMPT: f32 = 36.0;
const JOIN_PROMPT: f32 = 44.0;
/// The slots' pictures at their largest, in units: primary, secondary, items
const PICTURES: [[f32; 2]; 4] = [[170.0, 54.0], [90.0, 54.0], [88.0, 54.0], [88.0, 54.0]];

/// What is being played, as the page tells it: all of it data, whatever the game is
pub struct Shown {
    /// The game's name
    pub name: String,
    /// The facts under the difficulty, one a line
    pub facts: Vec<String>,
    /// What wins it
    pub wins: String,
    pub picture: Option<Rc<WellPicture>>,
}

/// Whose buttons the prompts show
pub struct Keys {
    /// Each place's player's own
    pub places: [Set; 4],
    /// The controller that may join next
    pub joiner: Set,
}

/// A font size with its scale, as `lobby_layout` gives them
type Size = (u32, u32);

/// A unit in the screen's pixels, which the game's font is sized by
fn px(ink: &Ink, u: f32) -> f32 {
    super::bitmap_text::Typeface::pixels(&ink.cx.ctx, u)
}

fn width(ink: &Ink, (size, scale): Size, words: &str) -> f32 {
    ink.face.width_at(&ink.cx.ctx, size, scale, words)
}

/// Words with the middle of their line at `at.y`; how wide they are
fn say(ink: &Ink, (size, scale): Size, at: Pos2, align: Align, words: &str, colour: Color32) -> f32 {
    let cx = ink.cx;
    // The font's height at a scale of one is what `height` gives below 1.25 pixels a unit
    let high = ink.face.height(&cx.ctx, size, 1.0 / cx.ctx.pixels_per_point()) * scale as f32;
    ink.face.draw_at(&cx.ctx, &cx.p, size, scale, Pos2::new(at.x, at.y - high / 2.0), align, words, colour);
    width(ink, (size, scale), words)
}

/// A line of body text with its middle at `at.y`; how wide it is
fn body(ink: &Ink, at: Pos2, align: Align, words: &str, colour: Color32) -> f32 {
    let galley = ink.body_galley(24.0, words, colour, f32::INFINITY);
    let size = galley.size();
    let x = if align == Align::Max { at.x - size.x } else { at.x };
    ink.cx.p.galley(Pos2::new(x, at.y - size.y / 2.0), galley, colour);
    size.x
}

impl OpsGear {
    /// Draws the page; what the mouse asked of the header, and the button of the last row it pressed
    pub(super) fn draw_players(&mut self, ui: &egui::Ui, page: &Players, shown: &Shown, keys: &Keys, back: &str) -> (Out, Option<Foot>) {
        let screen = ui.max_rect();
        let size = [screen.width(), screen.height()];
        let l = lobby(size);
        let cx = |u: f32| Cx { ctx: ui.ctx().clone(), p: ui.painter().clone(), u, origin: screen.min.to_vec2() };
        let (head, cx) = (cx(ol::unit(size)), cx(l.u));
        cx.p.rect_filled(screen, 0.0, BG);
        let out = self.draw_header(ui, &self.ink(&head), &mut self.glyphs.borrow_mut(), keys.places[0], Page::Players);
        self.draw_party(&cx, &l, page, keys);
        self.draw_game(&cx, &l, page, shown);
        (out, self.draw_foot(ui, &cx, &l, page, keys.places[0], back))
    }

    /// This PC's box: its name, how many are in, and the four places
    fn draw_party(&mut self, cx: &Cx, l: &Lay, page: &Players, keys: &Keys) {
        let u = l.u;
        let r = cx.rect(&l.pc);
        let count = page.lobby.places.iter().flatten().count();
        {
            let ink = self.ink(cx);
            ink.round(r, RADIUS, PANEL);
            cx.p.rect_stroke(r, RADIUS * u, Stroke::new((2.0 * u).max(1.0), EMPTY_EDGE), StrokeKind::Inside);
            let y = r.top() + 36.0 * u;
            say(&ink, large(px(&ink, u)), Pos2::new(r.left() + 24.0 * u, y), Align::Min, "THIS PC", TEXT);
            say(&ink, large(px(&ink, u)), Pos2::new(r.right() - 24.0 * u, y), Align::Max, &format!("{count} / {}", l.places.len()), TEXT);
        }
        for (i, seat) in seats(&page.lobby).into_iter().enumerate() {
            match seat {
                Seat::Taken => self.draw_taken(cx, &l.places[i], page, i, keys.places[i]),
                Seat::Join(team) => self.draw_join(cx, &l.places[i], page.lobby.kind, team, i, keys.joiner),
                Seat::Free => self.draw_vacant(cx, &l.places[i], "FREE", None),
                Seat::NoTeam { first } => self.draw_vacant(cx, &l.places[i], "NO TEAM", first.then_some("Put men in another team to play with more")),
            }
        }
    }

    /// The man a player plays: the first man of his team, or in Team Survival of the team as far down as his place
    fn man_of(&self, kind: Kind, place: usize, team: usize) -> Option<Member> {
        let bar = roster_model::bar(&self.plan);
        let men = match kind {
            Kind::Hunt => bar.get(team)?,
            Kind::TeamSurvival => bar.iter().filter(|t| !t.is_empty()).nth(place)?,
        };
        men.first().map(|&m| self.plan.members[m].clone())
    }

    fn draw_taken(&mut self, cx: &Cx, p: &Place, page: &Players, i: usize, set: Set) {
        let Some(player) = page.lobby.places[i].clone() else { return };
        let u = cx.u;
        let man = self.man_of(page.lobby.kind, i, player.team);
        let strength = if player.lost { FAINT } else { 1.0 };
        self.fill(cx, cx.rect(&p.ground), if player.lost { BG } else { SELECTED });
        self.place_face(cx, p, man.as_ref(), strength);
        let bar = cx.rect(&p.bar);
        let colour = self.team_colour(player.team);
        let words = if player.lost { TEXT } else { self.on_team(player.team) };
        self.round(cx, bar, RADIUS, if player.lost { RAISED } else { colour });
        if player.lost {
            cx.p.rect_stroke(bar, RADIUS * u, Stroke::new((3.0 * u).max(1.0), colour), StrokeKind::Inside);
        } else if page.lit == Some(i) {
            cx.p.rect_stroke(bar, RADIUS * u, Stroke::new((4.0 * u).max(1.0), TEXT), StrokeKind::Outside);
        }
        let x = say(&self.ink(cx), large(px(&self.ink(cx), u)), Pos2::new(bar.left() + 20.0 * u, bar.center().y), Align::Min, &format!("PLAYER {}", i + 1), words);
        self.bar_words(cx, bar, bar.left() + 20.0 * u + x, man.as_ref(), player.team, [words; 2]);
        self.draw_kit(cx, p, man.as_ref(), strength, EMPTY_EDGE);
        // Beside the bar: what his buttons do
        let ink = self.ink(cx);
        let side = cx.rect(&p.prompts);
        let (mut x, y) = (side.left(), side.center().y);
        if player.lost {
            body(&ink, Pos2::new(x, y), Align::Min, "Controller lost", TEXT);
            return;
        }
        if page.lobby.starting {
            return;
        }
        let g = &mut *self.glyphs.borrow_mut();
        if page.lobby.can_change() {
            x += prompts::tall(&ink, g, set, Pos2::new(x, y), Action::Move(Dir::Left), PROMPT, false, true) + 10.0 * u;
            x += body(&ink, Pos2::new(x, y), Align::Min, if page.lobby.kind == Kind::Hunt { "Change team" } else { "Change side" }, BODY) + 24.0 * u;
        }
        if i == 0 {
            say(&ink, text(22, px(&ink, u)), Pos2::new(side.right(), y), Align::Max, "COMMANDER", BODY);
        } else {
            x += prompts::tall(&ink, g, set, Pos2::new(x, y), Action::Back, PROMPT, false, true) + 10.0 * u;
            body(&ink, Pos2::new(x, y), Align::Min, "Leave", BODY);
        }
    }

    fn draw_join(&mut self, cx: &Cx, p: &Place, kind: Kind, team: usize, i: usize, set: Set) {
        let u = cx.u;
        let man = self.man_of(kind, i, team);
        self.fill(cx, cx.rect(&p.ground), BG);
        self.place_face(cx, p, man.as_ref(), FAINT);
        let bar = cx.rect(&p.bar);
        cx.p.rect_stroke(bar, RADIUS * u, Stroke::new((2.0 * u).max(1.0), TEXT), StrokeKind::Inside);
        let mut x = bar.left() + 20.0 * u;
        {
            let ink = self.ink(cx);
            x += prompts::tall(&ink, &mut self.glyphs.borrow_mut(), set, Pos2::new(x, bar.center().y), Action::Confirm, JOIN_PROMPT, false, true) + 16.0 * u;
            x += say(&ink, large(px(&ink, u)), Pos2::new(x, bar.center().y), Align::Min, "JOIN", TEXT);
        }
        self.bar_words(cx, bar, x, man.as_ref(), team, [DIM, BODY]);
        self.draw_kit(cx, p, man.as_ref(), FAINT, LINE);
    }

    fn draw_vacant(&self, cx: &Cx, p: &Place, word: &str, why: Option<&str>) {
        let ink = self.ink(cx);
        let ground = cx.rect(&p.ground);
        ink.fill(ground, BG);
        ink.outline(ground, 1.0, EMPTY_EDGE);
        let bar = cx.rect(&p.bar);
        say(&ink, large(px(&ink, cx.u)), Pos2::new(bar.left() + 20.0 * cx.u, bar.center().y), Align::Min, word, DIM);
        if let Some(why) = why {
            body(&ink, Pos2::new(bar.left() + 20.0 * cx.u, ground.top() + 104.0 * cx.u), Align::Min, why, DIM);
        }
    }

    fn place_face(&mut self, cx: &Cx, p: &Place, man: Option<&Member>, strength: f32) {
        let op = man.and_then(|m| rp::operative_of(&self.ops, m)).and_then(|k| self.ops.get(k)).cloned();
        let face = cx.rect(&p.face);
        self.face_picture(cx, face, op.as_ref(), Color32::WHITE);
        if strength < 1.0 {
            cx.p.rect_filled(face, 0.0, BG.gamma_multiply(1.0 - strength));
        }
    }

    /// In a bar, after the words that end at `x`: the man's surname and specialty, and the team at its right end, in the
    /// two colours of `inks`
    fn bar_words(&self, cx: &Cx, bar: Rect, x: f32, man: Option<&Member>, team: usize, inks: [Color32; 2]) {
        let (ink, u, y) = (self.ink(cx), cx.u, bar.center().y);
        let word = self.team_word(team);
        let right = bar.right() - 20.0 * u;
        let room = right - say(&ink, large(px(&ink, u)), Pos2::new(right, y), Align::Max, &word, inks[1]) - 20.0 * u;
        let Some(man) = man else { return };
        let mut x = x + 32.0 * u;
        let name = ol::fit(&Self::surname(&man.name), room - x, |t| width(&ink, text(24, px(&ink, u)), t));
        x += say(&ink, text(24, px(&ink, u)), Pos2::new(x, y), Align::Min, &name, inks[0]) + 16.0 * u;
        let specialty = rp::operative_of(&self.ops, man).and_then(|k| self.ops.get(k)).map(|o| o.specialty.to_ascii_uppercase()).unwrap_or_default();
        if x + width(&ink, text(22, px(&ink, u)), &specialty) <= room {
            say(&ink, text(22, px(&ink, u)), Pos2::new(x, y), Align::Min, &specialty, inks[0]);
        }
    }

    /// The five slots under a bar, in GEAR's order
    fn draw_kit(&mut self, cx: &Cx, p: &Place, man: Option<&Member>, strength: f32, rule: Color32) {
        let Some(man) = man else { return };
        let u = cx.u;
        let slots = kit_page::slots(man, &self.cat, &self.tables);
        let tint = Color32::WHITE.gamma_multiply(strength);
        let (names, lines) = if strength < 1.0 { (DIM, DIM) } else { (TEXT, BODY) };
        for (i, r) in p.slots.iter().enumerate() {
            let r = cx.rect(r);
            if i > 0 {
                let at = Rect::from_min_size(Pos2::new(r.left() - 13.0 * u, r.top() + 4.0 * u), egui::vec2(u.max(1.0), 88.0 * u));
                self.fill(cx, at, rule);
            }
            let (name, picture) = slots.face(i);
            let Some(&most) = PICTURES.get(i) else {
                self.draw_worn(cx, r, man, &name, picture.as_deref(), tint, [names, lines]);
                continue;
            };
            if let Some(pic) = picture {
                let area = Rect::from_min_size(r.min, egui::vec2(most[0], most[1]) * u);
                self.cut_picture(cx, &pic, true, area, u, tint);
            }
            let ink = self.ink(cx);
            let line = match i {
                0 | 1 => {
                    let w = if i == 0 { &slots.primary } else { &slots.secondary };
                    // An empty slot says so once
                    if w.magazines.is_empty() { String::new() } else { format!("{}  {}", w.ammo, spaced(&w.magazines)) }
                }
                _ => spaced(&slots.items[i - 2].count),
            };
            let name = ol::fit(&name, r.width(), |t| width(&ink, text(22, px(&ink, u)), t));
            say(&ink, text(22, px(&ink, u)), Pos2::new(r.left(), r.top() + 68.0 * u), Align::Min, &name, names);
            let line = ol::fit(&line, r.width(), |t| width(&ink, detail(px(&ink, u)), t));
            say(&ink, detail(px(&ink, u)), Pos2::new(r.left(), r.top() + 88.0 * u), Align::Min, &line, lines);
        }
    }

    /// The uniform: its figure from the head to the belt in a black well, its name and weight beside it
    #[allow(clippy::too_many_arguments)]
    fn draw_worn(&mut self, cx: &Cx, r: Rect, man: &Member, name: &str, picture: Option<&str>, tint: Color32, colours: [Color32; 2]) {
        let u = cx.u;
        let well = Rect::from_min_size(r.min, egui::vec2(84.0, 96.0) * u);
        self.fill(cx, well, Color32::BLACK);
        if let Some(tex) = picture.and_then(|p| self.tex(&cx.ctx, p, false)) {
            if let Some(&(b, w, h)) = picture.and_then(|p| self.figures.get(&p.to_ascii_lowercase())) {
                // The upper half of the figure, as wide as the well shows of it
                let high = (b[3] - b[1]) as f32 / 2.0;
                let wide = high * well.width() / well.height();
                let mid = (b[0] + b[2]) as f32 / 2.0;
                let (w, h) = (w.max(1) as f32, h.max(1) as f32);
                let uv = Rect::from_min_max(Pos2::new((mid - wide / 2.0) / w, b[1] as f32 / h), Pos2::new((mid + wide / 2.0) / w, (b[1] as f32 + high) / h));
                if let Some((dest, uv)) = super::facefit::clip(uv, well) {
                    cx.p.image(tex.id(), dest, uv, tint);
                }
            }
        }
        let ink = self.ink(cx);
        let x = r.left() + 96.0 * u;
        let weight = uniform::weight_word(&gear_model::file_of(man, 4));
        let name = uniform::beside_weight(name, weight.as_deref().unwrap_or_default());
        let name = ol::fit(&name, r.right() - x, |t| width(&ink, text(22, px(&ink, u)), t));
        say(&ink, text(22, px(&ink, u)), Pos2::new(x, r.top() + 34.0 * u), Align::Min, &name, colours[0]);
        if let Some(weight) = weight {
            say(&ink, text(22, px(&ink, u)), Pos2::new(x, r.top() + 60.0 * u), Align::Min, &weight.to_ascii_uppercase(), colours[1]);
        }
    }

    /// The right column: the level, the game, the facts, what wins it, and who has which team
    fn draw_game(&mut self, cx: &Cx, l: &Lay, page: &Players, shown: &Shown) {
        let u = cx.u;
        let ink = self.ink(cx);
        let picture = cx.rect(&l.picture);
        match &shown.picture {
            Some(p) => widgets::well(&ink, p, picture, None),
            None => ink.fill(picture, Color32::BLACK),
        }
        let (x, wide) = (picture.left(), picture.width());
        let y = |units: f32| cx.origin.y + units * u;
        let name = ol::fit(&shown.name, wide, |t| width(&ink, large(px(&ink, u)), t));
        say(&ink, large(px(&ink, u)), Pos2::new(x, y(468.0)), Align::Min, &name, TEXT);
        let level = (18, large(px(&ink, u)).1);
        let map = ol::fit(&self.header.mission, wide, |t| width(&ink, level, t));
        say(&ink, level, Pos2::new(x, y(522.0)), Align::Min, &map, BODY);
        let mut at = 590.0;
        let mut dx = 0.0;
        if let Some(t) = self.header.medal_row.and_then(|r| self.medal(&cx.ctx, r)) {
            let size = t.size_vec2() * (3.0 * u).floor().max(1.0);
            cx.p.image(t.id(), Rect::from_min_size(Pos2::new(x, y(at) - size.y / 2.0), size), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            dx = size.x + 12.0 * u;
        }
        say(&ink, text(24, px(&ink, u)), Pos2::new(x + dx, y(at)), Align::Min, &self.header.difficulty.to_ascii_uppercase(), TEXT);
        let along = page.along().map(|(n, full)| match n {
            0 => "NO AI TEAMMATES".to_string(),
            1 => "1 AI TEAMMATE".to_string(),
            n => format!("{n} AI TEAMMATES{}", if full { ", 16 IN ALL" } else { "" }),
        });
        for fact in shown.facts.iter().chain(&along) {
            at += 40.0;
            say(&ink, text(24, px(&ink, u)), Pos2::new(x, y(at)), Align::Min, fact, TEXT);
        }
        ink.body(Rect::from_min_size(Pos2::new(x, y(at + 28.0)), egui::vec2(wide, 160.0 * u)), 24.0, 5, &shown.wins, BODY);
        // Who has which team, or how many a side has
        let lobby = &page.lobby;
        let hunt = lobby.kind == Kind::Hunt;
        for (t, r) in l.heads(if hunt { 4 } else { 2 }).iter().enumerate() {
            let r = cx.rect(r);
            let there = !hunt || lobby.teams_with_men[t];
            let rule = if there { 8.0 * u } else { u.max(1.0) };
            ink.fill(Rect::from_min_size(r.min, egui::vec2(r.width(), rule)), if there { self.team_colour(t) } else { LINE });
            let (words, line, colour) = if hunt {
                let who = lobby.places.iter().position(|p| p.as_ref().is_some_and(|p| p.team == t));
                let line = who.map_or_else(|| if there { if page.backup == Backup::Full { "AI" } else { "FREE" }.to_string() } else { "NO MEN".to_string() }, |i| format!("PLAYER {}", i + 1));
                (text(24, px(&ink, u)), line, if who.is_some() { BODY } else { DIM })
            } else {
                let n = lobby.on_side(t);
                (large(px(&ink, u)), format!("{n} PLAYER{}", if n == 1 { "" } else { "S" }), if n > 0 { TEXT } else { DIM })
            };
            let middle = if hunt { 38.0 } else { 44.0 };
            let name = ol::fit(&self.team_word(t), r.width(), |w| width(&ink, words, w));
            say(&ink, words, Pos2::new(r.left(), r.top() + middle * u), Align::Min, &name, if there { TEXT } else { DIM });
            say(&ink, text(22, px(&ink, u)), Pos2::new(r.left(), r.top() + if hunt { 70.0 } else { 84.0 } * u), Align::Min, &line, colour);
        }
    }

    /// The last row; the button the mouse pressed
    fn draw_foot(&self, ui: &egui::Ui, cx: &Cx, l: &Lay, page: &Players, set: Set, back: &str) -> Option<Foot> {
        let u = cx.u;
        let ink = self.ink(cx);
        let g: &mut Glyphs = &mut self.glyphs.borrow_mut();
        let row = page.foot();
        let hold = page.lobby.hold();
        let mut wide = |a: Action| prompts::tall(&ink, g, set, Pos2::ZERO, a, PROMPT, false, false);
        let backup = format!("AI backup: {}", page.backup.name());
        // As wide as the longest choice, so that nothing beside it moves
        let longest = "AI backup: Partner";
        let measure = |w: &str| ink.body_galley(24.0, w, BODY, f32::INFINITY).size().x;
        let f = l.foot(FootWords {
            chip: width(&ink, text(24, px(&ink, u)), "PLAYER 1"),
            prompts: [wide(Action::Back), wide(Action::X), wide(Action::Y), wide(Action::Start)],
            back: measure(back),
            backup: row.contains(&Foot::Backup).then(|| measure(&backup).max(measure(longest))),
            free: row.contains(&Foot::Free).then(|| measure("Free the place")),
            play: width(&ink, large(px(&ink, u)), "PLAY"),
        });
        let chip = cx.rect(&f.chip);
        cx.p.hline(ui.max_rect().x_range(), cx.origin.y + (chip.top() - cx.origin.y) - 28.0 * u, Stroke::new(1.0, LINE));
        let team = page.lobby.places[0].as_ref().map_or(0, |p| p.team);
        ink.round(chip, RADIUS, self.team_colour(team));
        say(&ink, text(24, px(&ink, u)), chip.center(), Align::Center, "PLAYER 1", self.on_team(team));
        let mut pressed = None;
        let mut button = |foot: Foot, r: Rect| {
            let resp = ui.interact(r, egui::Id::new(("players-foot", foot as u8)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if page.ring == Some(foot) {
                ink.ring(r);
            }
            if resp.clicked() {
                pressed = Some(foot);
            }
            resp.hovered()
        };
        for (foot, r, act, word) in [(Foot::Back, Some(f.back), Action::Back, back), (Foot::Backup, f.backup, Action::X, backup.as_str()), (Foot::Free, f.free, Action::Y, "Free the place")] {
            let Some(r) = r.map(|r| cx.rect(&r)) else { continue };
            let hovered = button(foot, r);
            let x = r.left() + prompts::tall(&ink, g, set, Pos2::new(r.left(), r.center().y), act, PROMPT, false, true) + 10.0 * u;
            body(&ink, Pos2::new(x, r.center().y), Align::Min, word, if hovered { TEXT } else { BODY });
        }
        let play = cx.rect(&f.play);
        let ready = hold.is_none();
        let hovered = button(Foot::Play, play);
        ink.round(play, RADIUS, if ready { ACCENT } else { RAISED });
        if hovered && ready {
            cx.p.rect_stroke(play, RADIUS * u, Stroke::new(u.max(1.0), HOVER), StrokeKind::Inside);
        }
        let x = play.left() + 24.0 * u;
        let x = x + prompts::tall(&ink, g, set, Pos2::new(x, play.center().y), Action::Start, PROMPT, ready, true) + 16.0 * u;
        say(&ink, large(px(&ink, u)), Pos2::new(x, play.center().y), Align::Min, "PLAY", if ready { ON_ACCENT } else { DIM });
        let words = page.problem.clone().unwrap_or_else(|| note(hold));
        // At PLAY's side of the room between the buttons and PLAY, on two lines at most: a long reason is cut, never drawn over them
        let room = cx.rect(&f.note);
        let colour = if ready && page.problem.is_none() { BODY } else { TEXT };
        let galley = ink.note_galley(24.0, &words, colour, room.width(), 2);
        cx.p.galley(Pos2::new(room.right() - galley.size().x, room.center().y - galley.size().y / 2.0), galley, colour);
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::ops_gear::tests::bare;
    use crate::net::party::{Lobby, PadId};

    /// Two frames of the page with the mouse pressed and let go at `at`: what they asked for
    fn click(og: &mut OpsGear, page: &Players, at: Option<Pos2>) -> (Out, Option<Foot>) {
        let ctx = egui::Context::default();
        let shown = Shown { name: "HUNT".into(), facts: vec!["30 TERRORISTS".into()], wins: "Kill them.".into(), picture: None };
        let keys = Keys { places: [Set::Xbox; 4], joiner: Set::PlayStation };
        let mut last = (Out::Stay, None);
        for down in [None, Some(true), Some(false)] {
            let mut events = Vec::new();
            if let Some(pos) = at {
                events.push(egui::Event::PointerMoved(pos));
                events.extend(down.map(|pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }));
            }
            let input = egui::RawInput { events, focused: true, screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
            let _ = ctx.run_ui(input, |ui| last = og.draw_players(ui, page, &shown, &keys, "Back to gear"));
        }
        last
    }

    #[test]
    fn the_mouse_presses_the_last_row_and_no_place() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let pad = |n: u32| PadId(format!("pad{n}"));
        let mut page = Players::new(Lobby::new(1, Kind::Hunt, None, [true, true, true, false]));
        page.lobby.join(pad(1));
        page.lobby.join(pad(2));
        assert_eq!(click(&mut og, &page, Some(Pos2::new(1860.0, 1016.0))), (Out::Stay, Some(Foot::Play)));
        assert_eq!(click(&mut og, &page, Some(Pos2::new(230.0, 1016.0))).1, Some(Foot::Back));
        assert_eq!(click(&mut og, &page, Some(Pos2::new(600.0, 400.0))), (Out::Stay, None), "a place takes no click");
        page.lobby.lose(&pad(2));
        page.lobby.starting = true;
        assert_eq!(click(&mut og, &page, None), (Out::Stay, None), "a lost player and a start are drawn");
    }

    // "Not started: " and the program's path once ran over the AI backup's button
    #[test]
    fn a_long_reason_stays_beside_the_buttons() {
        let (_d, mut og) = bare(&[("A", "ASSAULT")]);
        let mut page = Players::new(Lobby::new(1, Kind::Hunt, None, [true; 4]));
        page.lobby.join(PadId("pad1".into()));
        let why = format!("Not started: {}rr.exe: The request is not supported. (os error 50)", "a folder with a long name\\".repeat(8));
        page.problem = Some(why.clone());
        let ctx = egui::Context::default();
        let shown = Shown { name: "HUNT".into(), facts: Vec::new(), wins: String::new(), picture: None };
        let keys = Keys { places: [Set::Xbox; 4], joiner: Set::Xbox };
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1920.0, 1080.0))), ..Default::default() };
        let out = ctx.run_ui(input, |ui| {
            og.draw_players(ui, &page, &shown, &keys, "Back to gear");
        });
        let boxes = |words: &str| out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().starts_with(words) => Some(t.visual_bounding_rect()),
            _ => None,
        }).collect::<Vec<_>>();
        let (note, backup) = (boxes("Not started: "), boxes("AI backup: "));
        assert_eq!((note.len(), backup.len()), (1, 1));
        assert!(note[0].left() > backup[0].right() && note[0].height() <= 64.0, "{note:?} over {backup:?}");
    }

    #[test]
    fn a_side_game_and_an_empty_roster_are_drawn() {
        let (_d, mut og) = bare(&[]);
        for (kind, teams) in [(Kind::TeamSurvival, [true; 4]), (Kind::Hunt, [false; 4])] {
            let page = Players::new(Lobby::new(1, kind, None, teams));
            assert_eq!(click(&mut og, &page, None), (Out::Stay, None));
        }
    }
}
