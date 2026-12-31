//! Undo and redo of the planning page: whole snapshots of the plan with the team, floor and
//! chosen point that were shown.

use super::orders::{PlanDoc, PointId};

/// The steps kept
pub const STEPS: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub doc: PlanDoc,
    pub team: u32,
    pub floor: i32,
    pub point: Option<PointId>,
    /// Which of the page's plan files the plan is of
    pub of: usize,
}

#[derive(Default)]
pub struct History {
    undo: std::collections::VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    open: Option<Snapshot>,
}

impl History {
    /// A change starts: `now` is what undo gives back. Calls before the `commit` belong to the
    /// same step, so a drag, a stroke or a stretch is one.
    pub fn begin(&mut self, now: &Snapshot) {
        if self.open.is_none() {
            self.open = Some(now.clone());
        }
    }

    /// The change is done: a step when the plan differs from what `begin` saw
    pub fn commit(&mut self, now: &Snapshot) -> bool {
        let Some(before) = self.open.take().filter(|b| b.doc != now.doc) else { return false };
        if self.undo.len() == STEPS {
            self.undo.pop_front();
        }
        self.undo.push_back(before);
        self.redo.clear();
        true
    }

    /// Whether there is no step to take back or make again
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.redo.is_empty() && self.open.is_none()
    }

    /// The plan before the last step; a step still open is closed first
    pub fn undo(&mut self, now: &Snapshot) -> Option<Snapshot> {
        self.commit(now);
        let back = self.undo.pop_back()?;
        self.redo.push(now.clone());
        Some(back)
    }

    pub fn redo(&mut self, now: &Snapshot) -> Option<Snapshot> {
        self.commit(now);
        let again = self.redo.pop()?;
        self.undo.push_back(now.clone());
        Some(again)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::orders::tests::plan;
    use crate::plan::steps::RoeSpeed;

    fn shot() -> Snapshot {
        Snapshot { doc: PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0")])), team: 1, floor: 0, point: Some(1), of: 0 }
    }

    fn change(h: &mut History, s: &mut Snapshot, x: f32) {
        h.begin(s);
        s.doc.edit(1, |p| p[0].at[0] = x);
        h.commit(s);
    }

    #[test]
    fn undo_and_redo_give_the_plan_with_its_team_floor_and_point() {
        let (mut h, mut s) = (History::default(), shot());
        let first = s.clone();
        assert_eq!(h.undo(&s), None);
        change(&mut h, &mut s, 5.0);
        let second = s.clone();
        s.floor = 2;
        s.team = 3;
        let back = h.undo(&s).unwrap();
        assert_eq!(back, first);
        let again = h.redo(&back).unwrap();
        assert_eq!(again.doc, second.doc);
        assert_eq!((again.floor, again.team), (2, 3), "what was shown when undone");
        assert_eq!(h.redo(&again), None);
        // A new change ends the redo
        let back = h.undo(&again).unwrap();
        let mut s = back;
        change(&mut h, &mut s, 9.0);
        assert_eq!(h.redo(&s), None);
    }

    #[test]
    fn a_drag_is_one_step_and_no_change_is_none() {
        let (mut h, mut s) = (History::default(), shot());
        let first = s.clone();
        h.begin(&s);
        for x in [2.0, 3.0, 4.0] {
            h.begin(&s);
            s.doc.edit(1, |p| p[0].at[0] = x);
        }
        assert!(h.commit(&s));
        assert_eq!(h.undo(&s).unwrap(), first);
        assert_eq!(h.undo(&first), None);
        let mut h = History::default();
        h.begin(&s);
        s.point = None;
        assert!(!h.commit(&s), "choosing another point is no step");
        assert_eq!(h.undo(&s), None);
        // Undo in the middle of a drag takes the drag back
        h.begin(&s);
        let held = s.clone();
        s.doc.edit(1, |p| p[0].speed = RoeSpeed::Blitz);
        assert_eq!(h.undo(&s).unwrap(), held);
    }

    #[test]
    fn two_hundred_steps_are_kept() {
        let (mut h, mut s) = (History::default(), shot());
        for i in 0..STEPS + 5 {
            change(&mut h, &mut s, 10.0 + i as f32);
        }
        let mut n = 0;
        while let Some(back) = h.undo(&s) {
            s = back;
            n += 1;
        }
        assert_eq!(n, STEPS);
        assert_eq!(s.doc.route(1).unwrap()[0].at[0], 14.0);
    }
}
