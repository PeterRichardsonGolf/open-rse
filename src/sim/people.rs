//! People passing each other, as the original's men do: every man's body is a cylinder that
//! blocks another man's, a man walking into another slides round him, a man who stands stuck
//! against someone turns his own collision off for a short while, and a junior man walked into by
//! a senior one steps aside. One rule for every man: the player's, his teammates', the
//! terrorists and the hostages. All pure: positions in, an answer out.

type V3 = [f32; 3];

/// How far past touching a man is pushed out of another's body
pub const PUSH_GAP: f32 = 0.5;
/// How long a stuck man walks through people at most, in seconds
pub const OFF_SECONDS: f32 = 3.5;
/// How far from where he turned it off a man must be, with no one in his way, for his collision to come back
pub const OFF_LEAVE: f32 = 10.0;
/// How long a man steps aside at most, in seconds
pub const YIELD_SECONDS: f32 = 3.0;
/// How far the man he steps aside for must be, in body radii, for the step aside to end
pub const YIELD_CLEAR: f32 = 3.0;
/// The rank of a terrorist's or a hostage's team before its first man (each man adds his place in his team)
pub const TEAM_RANK_BASE: u32 = 295;
/// The rank of a Rainbow team before its first man
pub const RAINBOW_RANK_BASE: u32 = 1;
/// The rank of the man the player plays
pub const PLAYER_RANK: u32 = 0;
/// How wide the body of a man woken after the start is from its middle
pub const WOKEN_RADIUS: f32 = 35.0;
/// How tall every man's body is as other men meet it, standing or crouched
pub const BODY_HEIGHT: f32 = 158.0;
/// How many of the men his move ran into a man keeps in his list
pub const BUMP_CAP: usize = 4;
/// The two stuck checks of a man who means to move: a small one (radius, seconds) and a wide one
pub const STUCK_NEAR: (f32, f32) = (2.5, 1.5);
pub const STUCK_WIDE: (f32, f32) = (17.5, 3.0);

/// par+: rainbow_ai
/// The longest a man is held back from passing one who fires, as a multiple of the usual stuck time
const HELD_AT_MOST: f32 = 2.0;

/// A man's body: where his feet are, how wide and how tall it is
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub feet: V3,
    pub radius: f32,
    pub height: f32,
}

/// Whether two bodies cut each other: closer across than their two radii, and their heights overlapping
pub fn overlap(a: Shape, b: Shape) -> bool {
    let (dx, dz) = (a.feet[0] - b.feet[0], a.feet[2] - b.feet[2]);
    let r = a.radius + b.radius;
    dx * dx + dz * dz < r * r && b.feet[1] + b.height > a.feet[1] && a.feet[1] + a.height > b.feet[1]
}

/// Where `mover` is put out of `other`'s body: along the line from the other's centre to his, just
/// past touching. Two men on the same spot part along +z. Only the mover moves; his height stays.
pub fn push_out(mover: Shape, other: Shape) -> V3 {
    let (dx, dz) = (mover.feet[0] - other.feet[0], mover.feet[2] - other.feet[2]);
    let (ux, uz) = if dx.abs() <= 1e-4 && dz.abs() <= 1e-4 { (0.0, 1.0) } else { let d = (dx * dx + dz * dz).sqrt(); (dx / d, dz / d) };
    let r = mover.radius + other.radius + PUSH_GAP;
    [other.feet[0] + ux * r, mover.feet[1], other.feet[2] + uz * r]
}

/// Whether a pair of men block each other: both have their collision on. With either off they pass through.
pub fn pair_blocks(mover_collides: bool, other_collides: bool) -> bool {
    mover_collides && other_collides
}

/// One other man as a mover's pass sees him
#[derive(Clone, Copy, Debug)]
pub struct Other {
    pub shape: Shape,
    pub collides: bool,
}

/// What a man's move came to among the others
#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    /// Where he ends: pushed round the bodies he met, or back where he was when one still holds him
    pub at: V3,
    /// Whether a body held him where he was
    pub held: bool,
    /// The others (their places in the list) his move ran into, blocking or not
    pub bumped: Vec<usize>,
}

/// A man's move from `from` to `to` among `others`. Every body the new place cuts is listed (the first
/// `BUMP_CAP` of them); each one
/// that blocks (`pair_blocks`) pushes him out of it in turn (`push_out`). If he still cuts a blocking
/// body after that, he stays at `from`. `clear` says whether the way to a pushed place is free of walls
/// and floor drops; a push that is not keeps him at `from` too.
pub fn pass(from: V3, to: V3, radius: f32, height: f32, collides: bool, others: &[Other], clear: impl Fn(V3) -> bool) -> Pass {
    pass_settled(from, to, radius, height, collides, others, |at| clear(at).then_some(at))
}

/// As `pass`, with `settle` giving the place a pushed man comes to rest at (his floor there), or none when the
/// way to it is not clear
pub fn pass_settled(from: V3, to: V3, radius: f32, height: f32, collides: bool, others: &[Other], settle: impl Fn(V3) -> Option<V3>) -> Pass {
    let mut at = to;
    let mut bumped = Vec::new();
    let mut pushed = false;
    for (k, o) in others.iter().enumerate() {
        let me = Shape { feet: at, radius, height };
        if !overlap(me, o.shape) {
            continue;
        }
        if bumped.len() < BUMP_CAP {
            bumped.push(k);
        }
        if pair_blocks(collides, o.collides) {
            at = push_out(me, o.shape);
            pushed = true;
        }
    }
    if !pushed {
        return Pass { at, held: false, bumped };
    }
    // Settled on his floor there, he must cut no blocking body
    let Some(settled) = settle(at) else {
        return Pass { at: from, held: true, bumped };
    };
    if others.iter().any(|o| pair_blocks(collides, o.collides) && overlap(Shape { feet: settled, radius, height }, o.shape)) {
        return Pass { at: from, held: true, bumped };
    }
    Pass { at: settled, held: false, bumped }
}

/// The others (their places in `others`) a body standing at `at` cuts, the first `BUMP_CAP` of them, with no
/// pushes between them: what a climber's move runs into
pub fn contacts(at: V3, radius: f32, height: f32, others: &[Other]) -> Vec<usize> {
    let me = Shape { feet: at, radius, height };
    others.iter().enumerate().filter(|(_, o)| overlap(me, o.shape)).map(|(k, _)| k).take(BUMP_CAP).collect()
}

/// The top floor at a point of the rooms that hold it (`floors` gives a room's floors there); none where no room
/// holds it
pub fn top_floor_at(rooms: &[u32], floors: impl Fn(u32) -> Vec<f32>) -> Option<f32> {
    rooms.iter().flat_map(|&r| floors(r)).reduce(f32::max)
}

/// Whether a man walked into by another steps aside for him: the one walked into is the junior (a
/// higher rank number), or the one walking is on a ladder and he is not. Both must have their
/// collision on, and a sitting or slouching man never steps aside.
pub fn makes_yield(bumper_rank: u32, other_rank: u32, bumper_on_ladder: bool, other_on_ladder: bool, both_collide: bool, other_sits: bool) -> bool {
    both_collide && !other_sits && (other_rank > bumper_rank || (bumper_on_ladder && !other_on_ladder))
}

/// The way a man steps aside (unit, across the floor): out of the line of the man who walked into him
/// (`d` from himself to that man, `v` that man's facing), on his own side of it, and half away from
/// him along that man's facing. None when that adds up to nothing (a zero facing).
pub fn yield_way(d: [f32; 2], v: [f32; 2]) -> Option<[f32; 2]> {
    let c = d[0] * v[1] - d[1] * v[0];
    let side = if c <= 0.0 { [v[1], -v[0]] } else { [-v[1], v[0]] };
    let angle = (d[0] * v[0] + d[1] * v[1]).clamp(-1.0, 1.0).acos();
    let along = if angle <= std::f32::consts::FRAC_PI_2 { [-v[0], -v[1]] } else { v };
    let e = [side[0] + along[0], side[1] + along[1]];
    let l = (e[0] * e[0] + e[1] * e[1]).sqrt();
    (l > 1e-6).then(|| [e[0] / l, e[1] / l])
}

/// A man stepping aside for another
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Yield {
    /// Who he steps aside for
    pub for_whom: Who,
    pub since: f32,
}

impl Yield {
    /// Whether the step aside is over: its time is up, or the other man is far enough away (3D)
    pub fn over(&self, now: f32, me: V3, him: V3, radius: f32) -> bool {
        let d2 = (me[0] - him[0]).powi(2) + (me[1] - him[1]).powi(2) + (me[2] - him[2]).powi(2);
        now - self.since > YIELD_SECONDS || d2 >= (YIELD_CLEAR * radius).powi(2)
    }
}

/// A man's collision turned off, and where and when
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnOn {
    pub at: V3,
    pub since: f32,
}

impl TurnOn {
    /// Whether his collision comes back on: the player plays him, or its time is up, or he is
    /// further than `OFF_LEAVE` from where it went off with no one in the way of his last move
    pub fn ends(&self, now: f32, me: V3, bumped_none: bool, player_played: bool) -> bool {
        let d2 = (me[0] - self.at[0]).powi(2) + (me[1] - self.at[1]).powi(2) + (me[2] - self.at[2]).powi(2);
        player_played || now - self.since > OFF_SECONDS || (d2 > OFF_LEAVE * OFF_LEAVE && bumped_none)
    }
}

/// One of a moving man's two stuck checks: where it was set and how long he has stayed within its radius
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Anchor {
    pub at: V3,
    pub for_secs: f32,
}

impl Anchor {
    /// One tick of a man who means to move: out of the radius the check is set again where he is;
    /// within it its time runs. True when it has run `secs`.
    pub fn step(&mut self, me: V3, dt: f32, (radius, secs): (f32, f32)) -> bool {
        let d2 = (me[0] - self.at[0]).powi(2) + (me[1] - self.at[1]).powi(2) + (me[2] - self.at[2]).powi(2);
        if d2 > radius * radius {
            *self = Anchor { at: me, for_secs: 0.0 };
            return false;
        }
        self.for_secs += dt;
        self.for_secs >= secs
    }
}

/// Whether a man moving through the rooms `mine` meets a man in the rooms `his`: they share a room, or
/// one of his rooms opens through a portal onto one of mine (`linked`). A man in no room keeps no one
/// out, nor is kept out.
pub fn meets(mine: &[u32], his: &[u32], linked: impl Fn(u32, u32) -> bool) -> bool {
    if mine.is_empty() || his.is_empty() {
        return true;
    }
    mine.iter().any(|&a| his.iter().any(|&b| a == b || linked(a, b)))
}

/// Who a man is among the sim's bodies
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    Player(usize),
    Npc(usize),
}

/// A man's part in passing people
#[derive(Clone, Debug, PartialEq)]
pub struct Man {
    /// Whether his body blocks other men's (on from the start)
    pub collides: bool,
    /// The men his last move ran into
    pub bumped: Vec<Who>,
    /// His collision, turned off while stuck, and when it comes back
    pub off: Option<TurnOn>,
    /// Stepping aside for someone
    pub yielding: Option<Yield>,
    /// The two stuck checks
    pub anchors: [Anchor; 2],
    /// His seniority: the lower the more senior
    pub rank: u32,
    /// Whether he meant to move (pressed a move key, or walked) the tick before
    pub meant_last: bool,
    /// Where his body faces, in degrees, as it last walked (a frozen body keeps it while the view flies free)
    pub facing: Option<f32>,
    /// Whether he took a step aside this tick (his plan waits that tick)
    pub stepped: bool,
    /// Whether he was on a ladder at any time in this tick's move
    pub on_ladder: bool,
    /// His collision turned off or back on, to take effect at his next move
    pub pending: Option<bool>,
    /// His step aside has run out or been refused: it is popped at his turn, after the bumps of those before him
    pub yield_over: bool,
    /// When he gave up, for his place at the end of his team (`Sim::stock_ai_rest`)
    pub gave_up: Option<f32>,
}

impl Default for Man {
    fn default() -> Man {
        Man { collides: true, bumped: Vec::new(), off: None, yielding: None, anchors: [Anchor::default(); 2], rank: TEAM_RANK_BASE, meant_last: false, facing: None, stepped: false, on_ladder: false, pending: None, yield_over: false, gave_up: None }
    }
}

impl Man {
    /// One tick of a man the AI plays who meant to move: whether either stuck check ran out (both are set again)
    pub fn stuck_step(&mut self, me: V3, dt: f32) -> bool {
        self.stuck_step_held(me, dt, false)
    }

    /// par+: rainbow_ai
    /// `stuck_step` for a man who may be `held` back from passing: held, a check that has run out is not set again,
    /// and he passes all the same once one has run `HELD_AT_MOST` times its usual time
    pub fn stuck_step_held(&mut self, me: V3, dt: f32, held: bool) -> bool {
        let near = self.anchors[0].step(me, dt, STUCK_NEAR);
        let wide = self.anchors[1].step(me, dt, STUCK_WIDE);
        let long = self.anchors[0].for_secs >= STUCK_NEAR.1 * HELD_AT_MOST || self.anchors[1].for_secs >= STUCK_WIDE.1 * HELD_AT_MOST;
        if (near || wide) && (!held || long) {
            self.anchors[0].for_secs = 0.0;
            self.anchors[1].for_secs = 0.0;
            return true;
        }
        false
    }

    /// Stuck: with someone in the way of his last move, or while stepping aside, he turns his
    /// collision off and stops stepping aside. True when it went off.
    pub fn on_stuck(&mut self, me: V3, now: f32) -> bool {
        if self.bumped.is_empty() && self.yielding.is_none() {
            return false;
        }
        self.yielding = None;
        self.yield_over = false;
        // Already off, his time off runs on from when it went off: nothing new
        if self.off.is_some() {
            return false;
        }
        // Off from his next move
        self.off = Some(TurnOn { at: me, since: now });
        self.pending = Some(false);
        true
    }

    /// Whether he steps aside this tick: a step aside he has, not yet run out
    pub fn steps_aside(&self) -> bool {
        self.yielding.is_some() && !self.yield_over
    }

    /// His collision as it was last turned off or on, from this move on
    pub fn apply_pending(&mut self) {
        if let Some(c) = self.pending.take() {
            self.collides = c;
        }
    }

    /// One tick of his collision while off: it comes back once `TurnOn::ends` says so. A man whose
    /// collision is off with no time set gets one from now.
    pub fn collision_step(&mut self, me: V3, now: f32, player_played: bool) {
        let Some(off) = self.off else {
            if !self.collides && self.pending.is_none() {
                self.off = Some(TurnOn { at: me, since: now });
            }
            return;
        };
        // Back on from his next move
        if off.ends(now, me, self.bumped.is_empty(), player_played) {
            self.off = None;
            self.pending = Some(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f32 = 36.25;
    const H: f32 = 158.0;

    fn man(at: V3) -> Shape {
        Shape { feet: at, radius: R, height: H }
    }

    #[test]
    fn a_man_meets_those_in_his_rooms_and_in_the_rooms_next_to_them_through_a_portal() {
        let linked = |a: u32, b: u32| (a, b) == (1, 2) || (a, b) == (2, 1);
        assert!(meets(&[1], &[1, 5], linked));
        assert!(meets(&[1, 7], &[2], linked));
        assert!(!meets(&[1], &[3], linked), "no portal between rooms 1 and 3");
        // Outside every room, no room keeps anyone out
        assert!(meets(&[], &[3], linked) && meets(&[3], &[], linked));
    }

    #[test]
    fn a_move_lists_at_most_four_of_the_men_it_ran_into_but_is_pushed_by_all() {
        let around: Vec<Other> = (0..6).map(|k| { let a = k as f32 * 1.0471976; Other { shape: man([a.cos() * 30.0, 0.0, a.sin() * 30.0]), collides: false } }).collect();
        let pass = pass([0.0, 0.0, -200.0], [0.0; 3], R, H, true, &around, |_| true);
        assert_eq!(pass.bumped.len(), BUMP_CAP);
        assert_eq!(pass.bumped, vec![0, 1, 2, 3]);
    }

    // A pushed man comes to rest on the floor of his pushed place; if he cuts a blocking body there he
    // stays where he was
    #[test]
    fn a_pushed_man_who_cuts_a_body_once_on_his_new_floor_stays_where_he_was() {
        let others = [Other { shape: man([0.0; 3]), collides: true }, Other { shape: man([73.0, 170.0, 0.0]), collides: true }];
        // Pushed out along +x to about 73, level: clear of the man standing 170 up
        let level = pass_settled([200.0, 0.0, 0.0], [10.0, 0.0, 0.0], R, H, true, &others, |at| Some(at));
        assert!(!level.held, "{level:?}");
        // The same place stands 20 up a step: now he cuts the man above
        let up = pass_settled([200.0, 0.0, 0.0], [10.0, 0.0, 0.0], R, H, true, &others, |at| Some([at[0], 20.0, at[2]]));
        assert!(up.held && up.at == [200.0, 0.0, 0.0], "{up:?}");
    }

    // With no facing to go by (a zero vector) there is no way to step aside
    #[test]
    fn a_man_with_no_facing_gives_no_way_to_step_aside() {
        assert_eq!(yield_way([1.0, 0.0], [0.0, 0.0]), None);
    }

    // A stuck man whose collision is already off keeps the time it went off: he cannot stay off past its
    // time by being stuck again
    #[test]
    fn a_stuck_check_while_collision_is_off_keeps_the_time_it_went_off() {
        let mut m = Man { bumped: vec![Who::Npc(1)], ..Man::default() };
        assert!(m.on_stuck([0.0; 3], 0.0));
        m.apply_pending();
        assert!(!m.collides);
        m.on_stuck([5.0, 0.0, 0.0], 2.0);
        assert_eq!(m.off, Some(TurnOn { at: [0.0; 3], since: 0.0 }));
    }

    // A climber's contacts are every body his place cuts, with no push between them: two bodies at the end of
    // his climb are both kept
    #[test]
    fn a_climbers_contacts_keep_every_body_his_place_cuts() {
        // A push off the first (to x 43) would take him out of the second
        let others = [Other { shape: man([-30.0, 0.0, 0.0]), collides: true }, Other { shape: man([0.0, 0.0, -60.0]), collides: true }];
        assert_eq!(contacts([0.0; 3], R, H, &others), vec![0, 1]);
    }

    // The floor probe of a step aside: the top floor at the point of the rooms that hold it. With a room stacked
    // over another, only the room holding the point counts: the upper room's floor is not taken for the lower's
    #[test]
    fn the_probe_takes_the_top_floor_of_the_room_holding_the_point() {
        let floors = |r: u32| match r {
            1 => vec![0.0],
            2 => vec![300.0],
            _ => vec![],
        };
        assert_eq!(top_floor_at(&[1], floors), Some(0.0));
        assert_eq!(top_floor_at(&[2], floors), Some(300.0));
        // A room with no floor there, beside one with: the one with a floor
        assert_eq!(top_floor_at(&[3, 1], floors), Some(0.0));
        // No room holds it, or the one that does has no floor there: none
        assert_eq!(top_floor_at(&[], floors), None);
        assert_eq!(top_floor_at(&[3], floors), None);
    }

    // A clear landing is not refused for a body cut only at the height before he settles on his floor
    #[test]
    fn a_pushed_man_clear_once_on_his_floor_is_not_held_for_a_body_he_cut_before_settling() {
        // The low body is met first and is clear of his way; the push is off the man at the origin
        let others = [Other { shape: man([143.0, -155.0, 0.0]), collides: true }, Other { shape: man([0.0; 3]), collides: true }];
        let p = pass_settled([200.0, 0.0, 0.0], [10.0, 0.0, 0.0], R, H, true, &others, |at| Some([at[0], 20.0, at[2]]));
        assert!(!p.held && (p.at[1] - 20.0).abs() < 1e-3, "{p:?}");
    }

    // A man already off who is stuck again is not turned off again: nothing new happens (nor is it logged)
    #[test]
    fn a_second_stuck_while_already_off_is_no_new_collision_off() {
        let mut m = Man { bumped: vec![Who::Npc(1)], ..Man::default() };
        assert!(m.on_stuck([0.0; 3], 0.0));
        assert!(!m.on_stuck([5.0, 0.0, 0.0], 2.0));
    }

    #[test]
    fn two_bodies_cut_each_other_only_closer_than_two_radii_and_at_overlapping_heights() {
        assert!(overlap(man([0.0, 0.0, 0.0]), man([72.0, 0.0, 0.0])));
        assert!(!overlap(man([0.0, 0.0, 0.0]), man([72.5, 0.0, 0.0])));
        assert!(overlap(man([0.0, 0.0, 0.0]), man([10.0, 150.0, 0.0])));
        assert!(!overlap(man([0.0, 0.0, 0.0]), man([10.0, 158.0, 0.0])));
    }

    #[test]
    fn a_pushed_man_goes_just_past_touching_along_the_line_from_the_other_and_keeps_his_height() {
        let at = push_out(man([10.0, 5.0, 0.0]), man([0.0, 0.0, 0.0]));
        assert!((at[0] - 73.0).abs() < 1e-3 && at[2].abs() < 1e-3 && at[1] == 5.0, "{at:?}");
        let same = push_out(man([0.0, 0.0, 0.0]), man([0.0, 0.0, 0.0]));
        assert!((same[2] - 73.0).abs() < 1e-3 && same[0].abs() < 1e-3);
    }

    #[test]
    fn a_man_walking_into_another_slides_round_him_and_lists_him() {
        let others = [Other { shape: man([0.0, 0.0, 0.0]), collides: true }];
        let p = pass([60.0, 0.0, -80.0], [20.0, 0.0, -30.0], R, H, true, &others, |_| true);
        assert!(!p.held);
        assert_eq!(p.bumped, vec![0]);
        assert!(!overlap(man(p.at), man([0.0, 0.0, 0.0])));
    }

    #[test]
    fn a_man_whose_collision_is_off_or_meets_one_whose_is_off_walks_through_but_still_lists_him() {
        let off = [Other { shape: man([0.0, 0.0, 0.0]), collides: false }];
        let p = pass([60.0, 0.0, 0.0], [20.0, 0.0, 0.0], R, H, true, &off, |_| true);
        assert_eq!((p.at, p.held, p.bumped.clone()), ([20.0, 0.0, 0.0], false, vec![0]));
        let on = [Other { shape: man([0.0, 0.0, 0.0]), collides: true }];
        let p = pass([60.0, 0.0, 0.0], [20.0, 0.0, 0.0], R, H, false, &on, |_| true);
        assert_eq!(p.at, [20.0, 0.0, 0.0]);
    }

    #[test]
    fn a_man_pushed_into_a_second_body_or_a_wall_stays_where_he_was() {
        // Two men side by side, a gap narrower than a body between them
        let others = [Other { shape: man([-40.0, 0.0, 0.0]), collides: true }, Other { shape: man([40.0, 0.0, 0.0]), collides: true }];
        // Pushed out of one and then the other in turn, he ends back out of the gap, touching neither
        let p = pass([0.0, 0.0, -100.0], [0.0, 0.0, -10.0], R, H, true, &others, |_| true);
        assert!(p.at[2] < -60.0 && others.iter().all(|o| !overlap(man(p.at), o.shape)), "{p:?}");
        assert_eq!(p.bumped, vec![0, 1]);
        // Pushed into a third man after the two: held where he was
        let ring = [others[0], others[1], Other { shape: man([0.0, 0.0, -70.0]), collides: true }];
        let p = pass([0.0, 0.0, -100.0], [0.0, 0.0, -10.0], R, H, true, &ring, |_| true);
        assert!(p.held && p.at == [0.0, 0.0, -100.0], "{p:?}");
        let one = [Other { shape: man([0.0, 0.0, 0.0]), collides: true }];
        let p = pass([60.0, 0.0, -80.0], [20.0, 0.0, -30.0], R, H, true, &one, |_| false);
        assert!(p.held && p.at == [60.0, 0.0, -80.0]);
    }

    #[test]
    fn two_men_meeting_on_a_stair_block_each_other_until_one_is_off() {
        // A step of 30 between them: their heights still overlap
        let above = [Other { shape: man([0.0, 30.0, 0.0]), collides: true }];
        let p = pass([0.0, 0.0, -60.0], [0.0, 0.0, -40.0], R, H, true, &above, |at| at[0].abs() < 1.0);
        assert!(p.at[2] <= -60.0 && !overlap(man(p.at), man([0.0, 30.0, 0.0])), "head on: no nearer, {p:?}");
        let p = pass([0.0, 0.0, -60.0], [0.0, 0.0, -40.0], R, H, false, &above, |at| at[0].abs() < 1.0);
        assert!(!p.held && p.at == [0.0, 0.0, -40.0], "his collision off: through");
    }

    #[test]
    fn two_men_meeting_in_a_doorway_block_each_other_until_one_is_off() {
        // A doorway a body wide: no push aside is clear of its walls
        let door = |at: V3| at[0].abs() < 1.0;
        let other = [Other { shape: man([0.0, 0.0, 0.0]), collides: true }];
        let p = pass([0.0, 0.0, -80.0], [0.0, 0.0, -60.0], R, H, true, &other, door);
        assert!(p.at[2] <= -60.0 && !overlap(man(p.at), man([0.0, 0.0, 0.0])), "head on: no nearer, {p:?}");
        let off = [Other { shape: man([0.0, 0.0, 0.0]), collides: false }];
        let p = pass([0.0, 0.0, -80.0], [0.0, 0.0, -60.0], R, H, true, &off, door);
        assert!(!p.held && p.bumped == vec![0]);
    }

    #[test]
    fn the_junior_man_walked_into_steps_aside_and_equals_do_not_unless_from_a_ladder() {
        assert!(makes_yield(PLAYER_RANK, RAINBOW_RANK_BASE + 1, false, false, true, false), "the player walks into a teammate");
        assert!(!makes_yield(RAINBOW_RANK_BASE + 1, PLAYER_RANK, false, false, true, false), "a teammate walks into the player");
        assert!(!makes_yield(1, 1, false, false, true, false), "two leaders");
        assert!(makes_yield(1, 1, true, false, true, false), "from a ladder");
        assert!(!makes_yield(1, 1, true, true, true, false));
        assert!(makes_yield(1, TEAM_RANK_BASE, false, false, true, false), "an operative walks into a terrorist");
        assert!(!makes_yield(TEAM_RANK_BASE, 1, false, false, true, false), "a terrorist walks into an operative");
        assert!(!makes_yield(0, 2, false, false, false, false), "collision off");
        assert!(!makes_yield(0, 2, false, false, true, true), "sitting");
    }

    #[test]
    fn the_step_aside_goes_out_of_the_line_on_his_own_side_and_away_along_the_other_mans_facing() {
        // He coming down +z at us from z = +10 (facing -z), we a little to his -x side
        let e = yield_way([0.1, 1.0], [0.0, -1.0]).unwrap();
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((e[0] + h).abs() < 1e-3 && (e[1] + h).abs() < 1e-3, "{e:?}");
        // He walking away from us, we behind him to his +x side: out to +x and back, away from him
        let e = yield_way([-0.1, 1.0], [0.0, 1.0]).unwrap();
        assert!((e[0] - h).abs() < 1e-3 && (e[1] + h).abs() < 1e-3, "{e:?}");
    }

    #[test]
    fn a_step_aside_ends_after_its_time_or_once_the_other_man_is_three_radii_away() {
        let y = Yield { for_whom: Who::Player(0), since: 1.0 };
        assert!(!y.over(3.9, [0.0; 3], [100.0, 0.0, 0.0], R));
        assert!(y.over(4.01, [0.0; 3], [100.0, 0.0, 0.0], R));
        assert!(y.over(2.0, [0.0; 3], [108.75, 0.0, 0.0], R));
    }

    #[test]
    fn collision_comes_back_after_its_time_or_away_and_clear_and_at_once_for_the_player() {
        let off = TurnOn { at: [0.0; 3], since: 0.0 };
        assert!(!off.ends(3.5, [5.0, 0.0, 0.0], true, false));
        assert!(off.ends(3.51, [5.0, 0.0, 0.0], true, false));
        assert!(!off.ends(1.0, [10.0, 0.0, 0.0], true, false));
        assert!(off.ends(1.0, [10.1, 0.0, 0.0], true, false));
        assert!(!off.ends(1.0, [20.0, 0.0, 0.0], false, false), "someone still in the way");
        assert!(off.ends(0.0, [0.0; 3], false, true));
    }

    #[test]
    fn a_moving_man_held_within_the_small_check_for_its_time_is_stuck() {
        let mut m = Man::default();
        let mut stuck = false;
        for k in 0..20 {
            stuck = m.stuck_step([k as f32 * 0.01, 0.0, 0.0], 0.1);
            if stuck {
                break;
            }
        }
        assert!(stuck && m.anchors[0].for_secs == 0.0);
        // Walking freely never is
        let mut m = Man::default();
        assert!(!(0..100).any(|k| m.stuck_step([k as f32 * 20.0, 0.0, 0.0], 0.1)));
    }

    #[test]
    fn stuck_against_someone_turns_collision_off_until_it_comes_back() {
        let mut m = Man { bumped: vec![Who::Npc(3)], ..Man::default() };
        assert!(m.on_stuck([0.0; 3], 5.0));
        // It goes off at his next move
        assert!(m.collides);
        m.apply_pending();
        assert!(!m.collides);
        m.collision_step([1.0, 0.0, 0.0], 6.0, false);
        m.apply_pending();
        assert!(!m.collides);
        m.collision_step([1.0, 0.0, 0.0], 8.6, false);
        m.apply_pending();
        assert!(m.collides && m.off.is_none());
        // Stuck with no one in the way leaves it on
        let mut m = Man::default();
        assert!(!m.on_stuck([0.0; 3], 5.0) && m.collides);
    }
}
