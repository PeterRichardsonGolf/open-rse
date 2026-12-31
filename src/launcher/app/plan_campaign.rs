//! "Start from a plan?" in a campaign mission: the mission's own list of plans and the choice, kept apart from the
//! custom missions'. A chosen plan brings its route, orders, teams, men and gear to PLAY; a man who cannot go is left
//! off and named. Nothing of the campaign's is written by choosing.

use std::sync::mpsc;

use super::super::plan_flow::{self, PlanFlow};
use super::super::plan_pick::PlanEntry;
use super::super::roster_model;
use super::{plan_play, Launcher};
use crate::mission::Difficulty;
use crate::plan::{Member, Plan};
use crate::shell::roster_page::operative_of;

#[derive(Default)]
pub struct CampaignAsk {
    /// The mission's list of plans
    pub flow: PlanFlow,
    job: Option<mpsc::Receiver<Vec<PlanEntry>>>,
    pub failed: bool,
    pub answered: bool,
    /// The plan chosen: PLAY starts from it in place of the campaign's own
    pub chosen: Option<Plan>,
    /// As `PlanAsk::mark`, for the campaign's roster
    pub mark: u64,
}

impl Launcher {
    /// The plan list the question shows: the campaign mission's, else the custom missions'
    pub(super) fn ask_list(&self) -> &PlanFlow {
        if self.campaign_session.is_some() { &self.campaign_ask.flow } else { &self.plan_flow }
    }

    /// The mission and difficulty the question is about
    pub(super) fn ask_mission(&self) -> Option<(String, Difficulty)> {
        match &self.campaign_session {
            Some(s) => Some((s.stem(), s.level())),
            None => Some((self.picked.clone()?, self.difficulty)),
        }
    }

    /// Whether the question's list is read; `ask_failed`: it could not be
    pub(super) fn ask_list_read(&self) -> bool {
        self.ask_mission().is_some_and(|(m, d)| self.ask_list().current(&plan_play::plan_key(&m, d)))
    }

    pub(super) fn ask_failed(&self) -> bool {
        match &self.campaign_session {
            Some(_) => self.campaign_ask.failed,
            None => self.picked.as_deref().is_some_and(|m| self.plan_failed.as_deref() == Some(self.plan_key(m).as_str())),
        }
    }

    /// In a campaign mission's flow, every frame: its list is read once, on another thread as the custom one is
    pub(super) fn ensure_campaign_plans(&mut self) {
        let Some(s) = self.campaign_session.clone() else { return };
        let (stem, level) = (s.stem(), s.level());
        let key = plan_play::plan_key(&stem, level);
        if let Some(rx) = &self.campaign_ask.job {
            match rx.try_recv() {
                Ok(mut list) => {
                    if let Some(draft) = self.plan_kept.drafts.get(&key) {
                        plan_flow::put_draft(&mut list, plan_play::draft_entry(&draft.doc, draft.file()));
                    }
                    self.campaign_ask.job = None;
                    self.campaign_ask.flow.refresh(&key, || list, None);
                }
                Err(mpsc::TryRecvError::Disconnected) => (self.campaign_ask.job, self.campaign_ask.failed) = (None, true),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            return;
        }
        if self.campaign_ask.failed || self.campaign_ask.flow.current(&key) {
            return;
        }
        let dp = self.campaign_dp(&s.pack);
        let mut inputs = self.plan_inputs(&stem);
        inputs.difficulty = level;
        inputs.file = crate::mission::named_over(&crate::mission::mission_dirs(&dp.roots), &stem, level);
        inputs.dp = dp;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(inputs.build());
        });
        self.campaign_ask.job = Some(rx);
    }

    /// The chosen plan is the one PLAY starts from, with its men on the roster: one who is not of this campaign's
    /// roster or cannot go is left off and named. A plan with no men of its own leaves the roster as it is
    pub(super) fn campaign_take(&mut self, plan: Plan) {
        self.gear();
        let og = self.opsgear.as_mut().expect("made above");
        if !plan.members.is_empty() {
            let can_go = |m: &Member| operative_of(&og.ops, m).map(|k| &og.ops[k]).is_some_and(|o| roster_model::fit(o) && !o.hidden && !o.barred);
            let (men, left): (Vec<Member>, Vec<Member>) = plan.members.iter().cloned().partition(can_go);
            og.note = None;
            og.load_roster(men);
            if !left.is_empty() {
                let names = left.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join("; ");
                let said = og.note.take().map(|n| format!("{n} ")).unwrap_or_default();
                og.note = Some(format!("{said}Left off, cannot go on this mission: {names}."));
            }
        }
        self.campaign_ask.mark = og.revision;
        self.campaign_ask.chosen = Some(plan);
    }

    /// The picture `--proof plan-ask` asks for from the campaign screen: its chosen mission entered as RESUME does
    pub(super) fn campaign_ask_proof(&mut self) {
        if self.state_proof.as_deref() != Some("plan-ask") {
            return;
        }
        if let Some((c, m)) = self.campaign_chosen().map(|(c, m)| (c.clone(), m.clone())) {
            self.campaign_resume(&c, &m);
        }
    }

    /// The plan PLAY starts a campaign mission from: the chosen one, else the campaign's own
    pub(super) fn campaign_plan_now(&self) -> Option<&Plan> {
        self.campaign_ask.chosen.as_ref().or(self.campaign_base.as_ref())
    }
}
