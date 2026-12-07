//! The frame times of a scene, and whether it kept to its budget. A scene's budget is a frame
//! rate (`fps = 60` in its list, 60 by default): it is under it when the median frame is slower
//! than the budget's frame.

/// The frames at the start of a scene that are not counted: textures load and the first
/// frames are slow whatever the scene does
pub const WARMUP_FRAMES: usize = 30;

/// The share of its budget a scene may fall short of before it is under it
pub const TOLERANCE: f32 = 0.95;

/// How a scene's frames went, in milliseconds
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Perf {
    pub median: f32,
    pub p95: f32,
    pub worst: f32,
    pub frames: usize,
}

/// The median, the 95th percentile and the worst of the frame times, or none for no frames
pub fn perf_of(times_ms: &[f32]) -> Option<Perf> {
    let mut t: Vec<f32> = times_ms.iter().copied().filter(|x| x.is_finite()).collect();
    if t.is_empty() {
        return None;
    }
    t.sort_by(f32::total_cmp);
    let at = |q: f32| t[(((t.len() - 1) as f32) * q).round() as usize];
    Some(Perf { median: at(0.5), p95: at(0.95), worst: t[t.len() - 1], frames: t.len() })
}

impl Perf {
    /// The frame rate the median frame gives
    pub fn fps(&self) -> f32 {
        1000.0 / self.median.max(1e-3)
    }

    /// Whether the scene runs slower than its budget (frames a second). A window that keeps to
    /// the display's rate gives a frame a little over the budget's own, so it has 5% to spare.
    pub fn under(&self, budget: f32) -> bool {
        self.fps() < budget * TOLERANCE
    }

    /// The results' form: the three times, the rate they give, and the budget
    pub fn summary(&self, budget: f32) -> String {
        format!("median {:.1}ms p95 {:.1}ms worst {:.1}ms fps {:.0} budget {budget:.0} {}", self.median, self.p95, self.worst, self.fps(), if self.under(budget) { "SLOW" } else { "ok" })
    }

    /// What the card says of a scene that is under its budget
    pub fn card_line(&self, budget: f32) -> String {
        format!("SLOW: {:.0} FPS, BUDGET {budget:.0}  (WORST {:.0} MS)", self.fps(), self.worst)
    }
}

/// Collects a scene's frame times, leaving out the warm-up
#[derive(Clone, Debug, Default)]
pub struct Frames {
    seen: usize,
    times: Vec<f32>,
}

impl Frames {
    pub fn push(&mut self, ms: f32) {
        self.seen += 1;
        if self.seen > WARMUP_FRAMES {
            self.times.push(ms);
        }
    }

    pub fn perf(&self) -> Option<Perf> {
        perf_of(&self.times)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_median_the_95th_and_the_worst() {
        assert_eq!(perf_of(&[]), None);
        let p = perf_of(&[16.0, 20.0, 10.0, 12.0, 100.0]).unwrap();
        assert_eq!((p.median, p.worst, p.frames), (16.0, 100.0, 5));
        assert_eq!(p.p95, 100.0);
        let many: Vec<f32> = (1..=100).map(|n| n as f32).collect();
        let p = perf_of(&many).unwrap();
        assert!((p.median - 51.0).abs() <= 1.0 && (p.p95 - 95.0).abs() <= 1.0 && p.worst == 100.0, "{p:?}");
    }

    #[test]
    fn a_scene_is_under_its_budget_when_the_median_frame_is_slower() {
        let p = perf_of(&[20.0, 20.0, 20.0]).unwrap();
        assert!((p.fps() - 50.0).abs() < 1e-3);
        assert!(p.under(60.0) && !p.under(30.0));
        assert!(!perf_of(&[17.1]).unwrap().under(60.0), "a frame at the display's rate is in budget");
        assert!(p.summary(60.0).ends_with("budget 60 SLOW") && p.summary(30.0).ends_with("budget 30 ok"));
        assert!(p.card_line(60.0).starts_with("SLOW: 50 FPS, BUDGET 60"));
    }

    #[test]
    fn the_warm_up_frames_are_not_counted() {
        let mut f = Frames::default();
        for _ in 0..WARMUP_FRAMES {
            f.push(500.0);
        }
        assert_eq!(f.perf(), None);
        f.push(10.0);
        f.push(12.0);
        assert_eq!(f.perf().unwrap().worst, 12.0);
    }
}
