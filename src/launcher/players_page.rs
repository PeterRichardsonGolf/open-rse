//! The launcher's side of the PLAYERS page: the lobby kept while the mission's other pages are visited, what is being
//! played as the page tells it, and what a press leads to.
//! par+: splitscreen

use eframe::egui;

use super::super::flow::Screen;
use super::super::focus::Action;
use super::super::lobby::{Out as Did, Page as Players};
use super::super::lobby_page::{Keys, Shown};
use super::super::ops_gear::Page;
use super::super::pad::PadNav;
use super::super::prompts::{self, Set};
use super::super::roster_model;
use crate::net::party::{Kind, Lobby, PadId};
use crate::pad::pointer::Ev;

/// How long a player's bar is lit after a press of A, in seconds: long enough to see from a couch
const LIT: f64 = 0.6;

#[derive(Default)]
pub(super) struct State {
    page: Option<Players>,
    lit_until: f64,
    proof: bool,
    /// Each controller with what its buttons do, and what they did this frame
    pads: Vec<(PadId, PadNav)>,
    did: Vec<(PadId, Action)>,
    /// PLAY was asked for while PLAYER 1 had no controller
    no_pad: bool,
    prints: Vec<(PadId, Set)>,
    /// The controller whose right stick last moved the pointer
    pointer: Option<PadId>,
    #[cfg(feature = "pad")]
    open: Option<crate::pad::sdl::SdlPads>,
    /// A test's controllers, read in place of the devices
    #[cfg(test)]
    scripted: Option<Vec<(PadId, crate::pad::PadState)>>,
}

impl State {
    /// What the controllers did, `states` as they are now: a new one joins the readers with nothing pressed yet, so that a
    /// button held while it came does nothing
    fn step(&mut self, states: Vec<(PadId, crate::pad::PadState)>) {
        for (id, state) in states {
            match self.pads.iter_mut().find(|(i, _)| *i == id) {
                Some((_, nav)) => self.did.extend(nav.step(&state).into_iter().map(|a| (id.clone(), a))),
                None => {
                    let mut nav = PadNav::default();
                    nav.resync(&state);
                    self.pads.push((id, nav));
                }
            }
        }
    }

    /// What PLAYER 1's controller did, taken from the page along with everyone else's
    fn commanders(&mut self) -> Vec<Action> {
        let first = self.page.as_ref().and_then(|p| p.lobby.places[0].as_ref()).and_then(|p| p.pad.clone());
        // With none yet, any controller is his
        std::mem::take(&mut self.did).into_iter().filter(|(id, _)| first.as_ref().is_none_or(|f| f == id)).map(|(_, a)| a).collect()
    }

    /// The controllers that are gone, and those that came back
    fn gone(&mut self, lost: &[PadId]) {
        self.pads.retain(|(id, _)| !lost.contains(id));
        let Some(page) = &mut self.page else { return };
        lost.iter().for_each(|id| page.lobby.lose(id));
        // One that went while no one looked, on another page, was never told of
        let off: Vec<PadId> = page.lobby.places.iter().flatten().filter_map(|p| p.pad.clone()).filter(|id| !self.pads.iter().any(|(i, _)| i == id)).collect();
        off.iter().for_each(|id| page.lobby.lose(id));
        self.pads.iter().for_each(|(id, _)| page.lobby.found(id));
    }
}

/// The commander's controller is the first that does anything while he has none: a split screen's windows take no keyboard
fn takes_command(page: &mut Players, pad: &PadId) {
    let known = page.lobby.places.iter().flatten().any(|p| p.pad.as_ref() == Some(pad));
    if let Some(first) = page.lobby.places[0].as_mut().filter(|p| p.pad.is_none() && !known) {
        first.pad = Some(pad.clone());
    }
}

/// Made-up controllers for a headless picture: `players-2` to `players-4` that many players, `players-lost` three with
/// the last one's controller off, `players-sides` three in Team Survival
fn proof(page: &mut Players, words: &str) {
    if words == "sides" {
        page.lobby = Lobby::new(page.lobby.party, Kind::TeamSurvival, None, page.lobby.teams_with_men);
    }
    let pad = |n: usize| PadId(format!("proof{n}"));
    for n in 2..=words.parse().unwrap_or(3) {
        page.lobby.join(pad(n));
    }
    if words == "lost" {
        page.lobby.lose(&pad(3));
    }
}

impl super::Launcher {
    /// MULTIPLAYER's SPLIT SCREEN: the mission flow for several players, on its hunts
    pub(super) fn open_couch(&mut self) {
        self.go(Screen::Flow(Page::Mission));
        self.origin = super::super::flow::Origin::Multiplayer;
        (self.couch, self.observe) = (true, false);
        if self.mode != super::Mode::TerroristHunt {
            self.switch_type(super::Mode::TerroristHunt);
        }
    }

    /// Whether the PLAYERS page reads the controllers itself: while it shows, a game it started included
    pub(super) fn couch_reads(&self) -> bool {
        self.screen == Screen::Flow(Page::Players) && self.screenshot.is_none()
    }

    /// Reads every player's controller. What they did is the page's own (`State::did`), so no other page gets any. While
    /// the game runs its windows have the controllers, and here they are let go
    pub(super) fn players_pads(&mut self, focused: bool) -> Vec<Action> {
        self.players.did.clear();
        #[cfg(test)]
        if let Some(states) = self.players.scripted.take() {
            self.players_step(states, focused);
            return Vec::new();
        }
        #[cfg(feature = "pad")]
        {
            if self.running.is_some() {
                (self.players.open, self.players.pads) = (None, Vec::new());
                self.pad.mouse_moved();
                return Vec::new();
            }
            if self.players.open.is_none() {
                self.pad.close();
                match crate::pad::sdl::SdlPads::open_all() {
                    Ok(pads) => self.players.open = Some(pads),
                    Err(e) => eprintln!("rrlaunch: no pads: {e}"),
                }
            }
            if let Some(mut open) = self.players.open.take() {
                let states = open.poll();
                self.players_step(states, focused);
                let lost = open.lost();
                self.players.gone(&lost);
                self.players.prints = self.players.pads.iter().filter_map(|(id, _)| {
                    let (family, model) = open.prints(id)?;
                    Some((id.clone(), prompts::set_for_model(prompts::Choice::Auto, super::Device::Pad, Some(family), model)))
                }).collect();
                self.players.open = Some(open);
            }
        }
        if !focused {
            self.players.did.clear();
        }
        // A question over the page is the commander's to answer
        if self.prompt.is_some() || self.plan_ask.up.is_some() {
            return self.players.commanders();
        }
        Vec::new()
    }

    /// What the controllers did, `states` as they are now. The pointer is PLAYER 1's: with no controller of his yet, the
    /// one that brings it up has it until it goes, and a click with it makes that one his
    fn players_step(&mut self, mut states: Vec<(PadId, crate::pad::PadState)>, focused: bool) {
        let first = self.players.page.as_ref().and_then(|p| p.lobby.places[0].as_ref()).and_then(|p| p.pad.clone());
        let holder = first.or_else(|| self.players.pointer.clone().filter(|_| self.pad.pointer_at().is_some()));
        let at = match &holder {
            Some(id) => states.iter().position(|(i, _)| i == id),
            None => states.iter().position(|(_, s)| crate::pad::pointer::Pointer::wakes(s)),
        };
        match at.filter(|_| focused) {
            Some(i) => {
                let (id, state) = &mut states[i];
                let did = self.pad.step_pointer(state);
                if let Some(page) = self.players.page.as_mut().filter(|_| did.iter().any(|e| matches!(e, Ev::Button(_, true)))) {
                    takes_command(page, id);
                    self.players.no_pad = false;
                }
                self.players.pointer = Some(id.clone());
            }
            None => self.pad.rest_pointer(states.first().map(|(_, s)| s.now)),
        }
        self.players.step(states);
    }

    /// The other pages have the pad again
    pub(super) fn close_players_pads(&mut self) {
        #[cfg(feature = "pad")]
        {
            self.players.open = None;
        }
        self.players.pads.clear();
    }

    /// The players of the game PLAY starts, each with his team and his controller: none but from the PLAYERS page
    pub(super) fn couch_seats(&self) -> Vec<(usize, PadId)> {
        if !self.couch {
            return Vec::new();
        }
        self.players.page.iter().flat_map(|p| p.lobby.places.iter().flatten()).filter_map(|p| Some((p.team, p.pad.clone()?))).collect()
    }

    /// The men of the AI who come along in the game PLAY starts
    pub(super) fn couch_backup(&self) -> crate::net::seats::Backup {
        self.players.page.as_ref().filter(|p| self.couch && p.lobby.kind == Kind::Hunt).map_or_else(Default::default, |p| p.backup)
    }

    /// The page: the commander's keys, mouse and controller act for PLAYER 1
    pub(super) fn players_page(&mut self, root: &mut egui::Ui, ctx: &egui::Context, pad: Vec<Action>) {
        let words = self.state_proof.take_if(|s| s.starts_with("players-"));
        let mut header = self.flow_prep();
        header.players_tab = true;
        let picked = self.picked.as_deref().and_then(|p| self.mission(p)).cloned();
        let shown = Shown {
            name: header.mode.to_ascii_uppercase(),
            facts: vec![format!("{} TERRORISTS", self.terrorists)],
            wins: "Kill all the terrorists.".to_string(),
            picture: picked.and_then(|m| m.picture).and_then(|p| self.well_of(&p)),
        };
        let back = if self.plannable() { "Back to plan" } else { "Back to gear" };
        // The made-up controllers of a headless picture are Xbox ones
        let proof_pads = words.is_some() || self.players.proof;
        self.players.proof = proof_pads;
        let set = if proof_pads { Set::Xbox } else { self.prompt_set() };
        let busy = self.running.is_some() || self.queued_play.is_some() || self.waiting_launch.is_some();
        let printed = |pad: Option<&PadId>| pad.and_then(|id| self.players.prints.iter().find(|(i, _)| i == id)).map_or(set, |(_, s)| *s);
        let places = std::array::from_fn(|i| printed(self.players.page.as_ref().and_then(|p| p.lobby.places[i].as_ref()).and_then(|p| p.pad.as_ref())));
        // Who may join next has a controller no one here plays with yet
        let joiner = printed(self.players.pads.iter().map(|(id, _)| id).find(|id| !self.players.page.iter().flat_map(|p| p.lobby.places.iter().flatten()).any(|p| p.pad.as_ref() == Some(*id))));
        let og = self.opsgear.as_mut().expect("made by flow_prep");
        og.set_header(header);
        og.set_pad(pad);
        let bar = roster_model::bar(&crate::plan::Plan { members: og.plan_members(), ..Default::default() });
        let men: [usize; 4] = std::array::from_fn(|t| bar[t].len());
        let teams = men.map(|n| n > 0);
        let page = self.players.page.get_or_insert_with(|| Players::new(Lobby::new(1, Kind::Hunt, None, teams)));
        page.men = men;
        if page.lobby.teams_with_men != teams {
            page.lobby.set_teams(teams);
        }
        if let Some(words) = words {
            proof(page, words.trim_start_matches("players-"));
        }
        let now = ctx.input(|i| i.time);
        if now >= self.players.lit_until {
            page.lit = None;
        }
        page.lobby.starting = busy;
        // What the last start came to, a server that could not start among it
        page.problem = self.players.no_pad.then(|| "Press a button on PLAYER 1's controller first".to_string()).or_else(|| self.last.clone().filter(|_| self.last_alert || self.start_kind == super::StartKind::Couch && !busy));
        let mut did = Did::Stay;
        for (pad, a) in std::mem::take(&mut self.players.did) {
            takes_command(page, &pad);
            self.players.no_pad = false;
            did = page.act(Some(&pad), a);
            if did != Did::Stay {
                break;
            }
        }
        for a in og.actions(ctx) {
            if did != Did::Stay {
                break;
            }
            did = page.act(None, a);
        }
        let (out, pressed) = og.draw_players(root, page, &shown, &Keys { places, joiner }, back);
        if let Some(foot) = pressed {
            did = page.press(foot);
        }
        match did {
            Did::Stay => self.header_out(ctx, out),
            Did::Light(place) => {
                page.lit = Some(place);
                self.players.lit_until = now + LIT;
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(LIT));
            }
            Did::Back => self.go(Screen::Flow(if self.plannable() { Page::Plan } else { Page::Gear })),
            Did::Play => {
                page.lobby.starting = false;
                self.players.no_pad = page.lobby.places[0].as_ref().is_some_and(|p| p.pad.is_none());
                if !self.players.no_pad {
                    self.play_squad(ctx);
                }
            }
        }
        // Controllers are looked at as often as a game would
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::lobby::Foot;
    use super::super::super::multiplayer::Tab;
    use super::super::tests::{hunt_launcher, step_with};
    use super::super::{Launcher, Mode};
    use super::*;
    use crate::pad::PadState;

    fn pad(n: u8) -> PadId {
        PadId(format!("pad{n}"))
    }

    /// The launcher after MULTIPLAYER, SPLIT SCREEN, CHOOSE MISSION
    fn couch(dir: &std::path::Path, ctx: &egui::Context) -> Launcher {
        let mut l = hunt_launcher(dir);
        l.mode = Mode::Assault;
        l.go(Screen::Multiplayer);
        step_with(&mut l, ctx, vec![], vec![]);
        for _ in 0..2 {
            step_with(&mut l, ctx, vec![], vec![Action::RB]);
        }
        assert_eq!(l.mp.as_ref().unwrap().tab, Tab::Split);
        step_with(&mut l, ctx, vec![], vec![Action::Start]);
        l
    }

    /// The PLAYERS page with what the controllers did in this frame
    fn frame(l: &mut Launcher, ctx: &egui::Context, did: Vec<(PadId, Action)>) {
        l.players.did = did;
        step_with(l, ctx, vec![], vec![]);
    }

    #[test]
    fn split_screen_stands_beside_host_and_join() {
        let (dir, ctx) = (tempfile::tempdir().unwrap(), egui::Context::default());
        let mut l = couch(dir.path(), &ctx);
        assert_eq!((l.screen, l.couch, l.mode), (Screen::Flow(Page::Mission), true, Mode::TerroristHunt));
        assert!(l.specs.is_empty(), "nothing starts yet");
        l.go_back();
        assert_eq!((l.screen, l.couch), (Screen::Multiplayer, false));
    }

    #[test]
    fn play_leads_to_the_players_and_only_there_starts_the_game() {
        let (dir, ctx) = (tempfile::tempdir().unwrap(), egui::Context::default());
        let mut l = couch(dir.path(), &ctx);
        assert!(l.flow_prep().players_tab);
        l.play_squad(&ctx);
        assert_eq!(l.screen, Screen::Flow(Page::Players));
        assert!(l.specs.is_empty() && l.queued_play.is_none());
    }

    #[test]
    fn playing_alone_has_no_players_tab() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = hunt_launcher(dir.path());
        l.go(Screen::Flow(Page::Mission));
        assert!(!l.flow_prep().players_tab);
        assert!(l.couch_seats().is_empty());
    }

    /// One frame of the window as it runs, the pointer's events put into its input, with the controllers as they are now
    fn read(l: &mut Launcher, ctx: &egui::Context, now: &mut f64, states: Vec<(PadId, PadState)>) {
        use eframe::App;
        *now += 0.1;
        let mut input = egui::RawInput { focused: true, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        l.raw_input_hook(ctx, &mut input);
        l.players.scripted = Some(states.into_iter().map(|(id, s)| (id, PadState { now: *now, ..s })).collect());
        let _ = ctx.run_ui(input, |ui| l.frame(ui, None));
    }

    /// The PLAYERS page as it opens, with two controllers and no one playing with either yet
    fn players(dir: &std::path::Path, ctx: &egui::Context, now: &mut f64) -> Launcher {
        let mut l = couch(dir, ctx);
        l.go(Screen::Flow(Page::Players));
        for _ in 0..2 {
            read(&mut l, ctx, now, vec![(pad(1), PadState::default()), (pad(2), PadState::default())]);
        }
        l
    }

    fn stick(rx: f32, ry: f32) -> PadState {
        PadState { rx, ry, ..PadState::default() }
    }

    #[test]
    fn the_commanders_right_stick_moves_the_pointer_here_too_and_no_one_elses() {
        let (dir, ctx, mut now) = (tempfile::tempdir().unwrap(), egui::Context::default(), 0.0);
        let mut l = players(dir.path(), &ctx, &mut now);
        // No one has the command yet: whoever moves it
        read(&mut l, &ctx, &mut now, vec![(pad(1), stick(0.0, 0.0)), (pad(2), stick(1.0, 0.0))]);
        let first = l.pad.pointer_at().expect("the stick brings the pointer up");
        read(&mut l, &ctx, &mut now, vec![(pad(1), stick(0.0, 0.0)), (pad(2), stick(1.0, 0.0))]);
        assert!(l.pad.pointer_at().unwrap()[0] > first[0]);
        // PLAYER 1 plays with the first controller: only its stick moves it now
        l.players.page.as_mut().unwrap().lobby.places[0].as_mut().unwrap().pad = Some(pad(1));
        let at = l.pad.pointer_at().unwrap();
        read(&mut l, &ctx, &mut now, vec![(pad(1), stick(0.0, 0.0)), (pad(2), stick(1.0, 0.0))]);
        assert_eq!(l.pad.pointer_at(), Some(at));
        read(&mut l, &ctx, &mut now, vec![(pad(1), stick(-1.0, 0.0)), (pad(2), stick(0.0, 0.0))]);
        assert!(l.pad.pointer_at().unwrap()[0] < at[0]);
        assert!(l.device == super::super::super::pad::Device::Pad);
    }

    #[test]
    fn a_click_with_rt_presses_the_last_row_and_gives_its_controller_the_command() {
        let (dir, ctx, mut now) = (tempfile::tempdir().unwrap(), egui::Context::default(), 0.0);
        let mut l = players(dir.path(), &ctx, &mut now);
        let back = ctx.viewport(|v| v.prev_pass.widgets.get(egui::Id::new(("players-foot", Foot::Back as u8))).map(|w| w.rect)).expect("the last row's BACK");
        l.pointer_from = Some(back.center());
        let rt = PadState { rt: 1.0, ..PadState::default() };
        for (k, s) in [stick(0.16, 0.0), PadState::default(), rt, PadState::default(), PadState::default()].into_iter().enumerate() {
            read(&mut l, &ctx, &mut now, vec![(pad(1), PadState::default()), (pad(2), s)]);
            if k == 2 {
                assert_eq!(l.players.page.as_ref().unwrap().lobby.places[0].as_ref().unwrap().pad, Some(pad(2)));
            }
        }
        assert_ne!(l.screen, Screen::Flow(Page::Players), "BACK leaves the page");
    }

    #[test]
    fn the_pointer_goes_when_its_controller_does() {
        let (dir, ctx, mut now) = (tempfile::tempdir().unwrap(), egui::Context::default(), 0.0);
        let mut l = players(dir.path(), &ctx, &mut now);
        read(&mut l, &ctx, &mut now, vec![(pad(1), stick(1.0, 0.0))]);
        assert!(l.pad.pointer_at().is_some());
        read(&mut l, &ctx, &mut now, vec![(pad(2), PadState::default())]);
        assert_eq!(l.pad.pointer_at(), None);
    }

    #[test]
    fn each_controller_is_a_player_and_plays_with_it() {
        let (dir, ctx) = (tempfile::tempdir().unwrap(), egui::Context::default());
        let mut l = couch(dir.path(), &ctx);
        l.go(Screen::Flow(Page::Players));
        frame(&mut l, &ctx, vec![]);
        l.players.page.as_mut().unwrap().lobby.set_teams([true; 4]);
        let page = l.players.page.as_mut().unwrap();
        // The first controller that does anything is the commander's, the next that presses A a second player's
        takes_command(page, &pad(1));
        page.act(Some(&pad(1)), Action::Confirm);
        takes_command(page, &pad(2));
        page.act(Some(&pad(2)), Action::Confirm);
        let seats = l.couch_seats();
        assert_eq!(seats.iter().map(|s| s.1.clone()).collect::<Vec<_>>(), [pad(1), pad(2)]);
        assert_ne!(seats[0].0, seats[1].0, "each his own team");
        assert_eq!(l.spec("T_THT").couch, seats);
    }

    #[test]
    fn a_button_held_while_a_controller_comes_does_nothing() {
        let mut state = State::default();
        let held = crate::pad::PadState { buttons: crate::pad::Btn::South.bit(), ..Default::default() };
        state.step(vec![(pad(1), held.clone())]);
        state.step(vec![(pad(1), held.clone())]);
        assert!(state.did.is_empty());
        state.step(vec![(pad(1), Default::default())]);
        state.step(vec![(pad(1), held)]);
        // A acts when it is let go of
        state.step(vec![(pad(1), Default::default())]);
        assert_eq!(state.did, [(pad(1), Action::Confirm)]);
    }

    #[test]
    fn a_question_is_answered_by_the_commander_alone() {
        let mut state = State::default();
        state.did = vec![(pad(2), Action::Confirm), (pad(1), Action::Back)];
        let mut page = Players::new(Lobby::new(1, Kind::Hunt, None, [true; 4]));
        takes_command(&mut page, &pad(1));
        state.page = Some(page);
        assert_eq!(state.commanders(), [Action::Back]);
        assert!(state.did.is_empty(), "and none of it reaches the page under the question");
    }

    #[test]
    fn a_controller_turned_off_on_another_page_is_lost_when_the_players_show_again() {
        let mut state = State::default();
        let mut page = Players::new(Lobby::new(1, Kind::Hunt, None, [true; 4]));
        takes_command(&mut page, &pad(1));
        page.lobby.join(pad(2));
        state.page = Some(page);
        state.step(vec![(pad(1), Default::default())]);
        state.gone(&[]);
        let lost = |s: &State| s.page.as_ref().unwrap().lobby.places.iter().flatten().map(|p| p.lost).collect::<Vec<_>>();
        assert_eq!(lost(&state), [false, true]);
        state.step(vec![(pad(2), Default::default())]);
        state.gone(&[]);
        assert_eq!(lost(&state), [false, false]);
    }

    #[test]
    fn a_server_that_cannot_start_says_so_on_the_page() {
        let (dir, ctx) = (tempfile::tempdir().unwrap(), egui::Context::default());
        let mut l = couch(dir.path(), &ctx);
        l.go(Screen::Flow(Page::Players));
        (l.last, l.last_alert) = (Some("The split-screen game could not start.".into()), true);
        frame(&mut l, &ctx, vec![]);
        assert_eq!(l.players.page.as_ref().unwrap().problem.as_deref(), Some("The split-screen game could not start."));
    }
}
