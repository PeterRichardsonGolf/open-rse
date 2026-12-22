//! Whom each elite operative fights: the most dangerous terrorist first. A terrorist aiming at
//! the team comes before one facing it, and that before the rest; the shooters are shared out so
//! that the worst threat gets two and no more, and a member keeps his target until a worse one
//! comes into his sight.

type V3 = [f32; 3];

/// Ours: how far (degrees) a terrorist's facing may be off the bearing to an operative for him to
/// count as aiming at him, when he has his weapon up. A gun at the shoulder points about as true
/// as the shooter's body does, and a shot lands near the line within this much.
pub const AIMING_CONE: f32 = 15.0;

/// Ours: how far (degrees) a terrorist's facing may be off the bearing to an operative for him to
/// count as facing him: the width of a man's attention, wider than the aim above and about the
/// terrorists' own view's half-angle.
pub const FACING_CONE: f32 = 45.0;

/// A terrorist as an operative sees him, firsthand
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreatView {
    /// The team's number for him (a terrorist seen with his own eyes is known by his index)
    pub contact: u32,
    pub npc: Option<usize>,
    /// Where the shot goes
    pub aim: V3,
    /// How far he is from the nearest operative who sees him
    pub dist: f32,
    pub firsthand: bool,
    /// He has his weapon up, and faces an operative within `AIMING_CONE`
    pub aiming_at_us: bool,
    /// He faces an operative within `FACING_CONE`
    pub facing_us: bool,
}

/// How dangerous he is, lowest first: 0 aiming at us, 1 facing us, 2 the rest
pub fn priority(t: &ThreatView) -> u8 {
    if t.aiming_at_us {
        0
    } else if t.facing_us {
        1
    } else {
        2
    }
}

/// Whether a terrorist at `from`, whose yaw is `yaw` degrees, faces the point `to` within `cone`
/// degrees. A terrorist's yaw is the opposite of a player's: it faces (sin yaw, cos yaw) where
/// a player's yaw looks along (-sin yaw, -cos yaw), so a player's own yaw has to be negated
/// before it is given here, and this takes a terrorist's as it is stored.
pub fn faces(yaw: f32, from: V3, to: V3, cone: f32) -> bool {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    if dx * dx + dz * dz < 1.0 {
        return true;
    }
    let bearing = dx.atan2(dz).to_degrees();
    let mut off = (bearing - yaw) % 360.0;
    if off > 180.0 {
        off -= 360.0;
    } else if off < -180.0 {
        off += 360.0;
    }
    off.abs() <= cone
}

/// A member looking for a target
#[derive(Clone, Debug, PartialEq)]
pub struct Seeker {
    pub slot: usize,
    /// The terrorists he sees, by contact, and how far each is from him
    pub sees: Vec<(u32, f32)>,
    /// The one he is fighting now
    pub current: Option<u32>,
}

/// The contact each seeker fights (`None` when he sees none), in the seekers' order:
/// - the threats go in turn by (priority, distance of the nearest seeker who sees it, contact);
/// - a priority-0 threat takes up to two shooters, any other one;
/// - among those who see it, the one fighting it already goes first, then the nearest, then the
///   lowest slot;
/// - a member does not leave his target for another of the same priority or worse, only for a
///   better one in his sight;
/// - a member left over shares a threat he sees: his own if it is as dangerous as any he sees,
///   else the most dangerous, nearest.
pub fn assign(seekers: &[Seeker], threats: &[ThreatView]) -> Vec<Option<u32>> {
    let prio = |c: u32| threats.iter().find(|t| t.contact == c).map_or(2, priority);
    let sees = |s: &Seeker, c: u32| s.sees.iter().find(|(id, _)| *id == c).map(|(_, d)| *d);
    // The distance of the nearest seeker who sees it, or its own when none does
    let nearest = |t: &ThreatView| {
        let d = seekers.iter().filter_map(|s| sees(s, t.contact)).fold(f32::MAX, f32::min);
        if d == f32::MAX { t.dist } else { d }
    };
    let mut order: Vec<&ThreatView> = threats.iter().collect();
    order.sort_by(|a, b| {
        priority(a).cmp(&priority(b)).then(nearest(a).total_cmp(&nearest(b))).then(a.contact.cmp(&b.contact))
    });
    // His target stays his unless a better one is in his sight
    let keeps_other = |s: &Seeker, c: u32| s.current.is_some_and(|cur| cur != c && sees(s, cur).is_some() && prio(cur) <= prio(c));
    let mut out: Vec<Option<u32>> = vec![None; seekers.len()];
    for t in &order {
        let room = if priority(t) == 0 { 2 } else { 1 };
        let mut able: Vec<(usize, f32)> = seekers
            .iter()
            .enumerate()
            .filter(|(i, s)| out[*i].is_none() && !keeps_other(s, t.contact))
            .filter_map(|(i, s)| sees(s, t.contact).map(|d| (i, d)))
            .collect();
        able.sort_by(|a, b| {
            let held = |i: usize| u8::from(seekers[i].current != Some(t.contact));
            held(a.0).cmp(&held(b.0)).then(a.1.total_cmp(&b.1)).then(seekers[a.0].slot.cmp(&seekers[b.0].slot))
        });
        for (i, _) in able.into_iter().take(room) {
            out[i] = Some(t.contact);
        }
    }
    // The rest share what they see
    for (i, s) in seekers.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        out[i] = s
            .sees
            .iter()
            .min_by(|a, b| {
                prio(a.0).cmp(&prio(b.0)).then(u8::from(s.current != Some(a.0)).cmp(&u8::from(s.current != Some(b.0)))).then(a.1.total_cmp(&b.1)).then(a.0.cmp(&b.0))
            })
            .map(|(c, _)| *c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn threat(contact: u32, aiming: bool, facing: bool) -> ThreatView {
        ThreatView { contact, npc: Some(contact as usize), aim: [0.0; 3], dist: 500.0, firsthand: true, aiming_at_us: aiming, facing_us: facing }
    }

    fn seeker(slot: usize, sees: &[(u32, f32)], current: Option<u32>) -> Seeker {
        Seeker { slot, sees: sees.to_vec(), current }
    }

    #[test]
    fn a_terrorist_aiming_at_us_comes_before_a_nearer_one() {
        let threats = [threat(1, false, true), threat(2, true, true)];
        let out = assign(&[seeker(0, &[(1, 300.0), (2, 900.0)], None)], &threats);
        assert_eq!(out, vec![Some(2)]);
    }

    #[test]
    fn one_facing_us_comes_before_one_facing_away() {
        let threats = [threat(1, false, false), threat(2, false, true)];
        let out = assign(&[seeker(0, &[(1, 300.0), (2, 900.0)], None)], &threats);
        assert_eq!(out, vec![Some(2)]);
        assert_eq!((priority(&threats[0]), priority(&threats[1]), priority(&threat(3, true, false))), (2, 1, 0));
    }

    #[test]
    fn two_may_share_the_shooter_and_no_more() {
        // Three members see the one aiming at us, and one more terrorist: two take the first
        let threats = [threat(1, true, true), threat(2, false, false)];
        let all = [(1, 400.0), (2, 600.0)];
        let out = assign(&[seeker(0, &all, None), seeker(1, &all, None), seeker(2, &all, None)], &threats);
        assert_eq!(out.iter().filter(|c| **c == Some(1)).count(), 2, "{out:?}");
        assert_eq!(out.iter().filter(|c| **c == Some(2)).count(), 1, "{out:?}");
        // One facing us takes one shooter and the next threat the next; the third shares
        let out = assign(&[seeker(0, &all, None), seeker(1, &all, None), seeker(2, &all, None)], &[threat(1, false, true), threat(2, false, false)]);
        assert_eq!(out, vec![Some(1), Some(2), Some(1)]);
        // A member who sees only the full one is left to share it
        let out = assign(&[seeker(0, &[(1, 400.0)], None), seeker(1, &[(1, 450.0)], None), seeker(2, &[(1, 500.0)], None)], &[threat(1, true, true)]);
        assert_eq!(out, vec![Some(1); 3]);
    }

    #[test]
    fn a_member_keeps_its_target_until_a_worse_one_shows() {
        let threats = [threat(1, false, false), threat(2, false, false)];
        // Both are as dangerous: he keeps his own though the other is nearer
        let out = assign(&[seeker(0, &[(1, 800.0), (2, 200.0)], Some(1))], &threats);
        assert_eq!(out, vec![Some(1)]);
        // One aiming at us shows: he leaves it
        let threats = [threat(1, false, false), threat(2, true, true)];
        let out = assign(&[seeker(0, &[(1, 800.0), (2, 2000.0)], Some(1))], &threats);
        assert_eq!(out, vec![Some(2)]);
        // His own is out of his sight: he takes the nearest
        let out = assign(&[seeker(0, &[(2, 200.0), (3, 100.0)], Some(1))], &[threat(2, false, false), threat(3, false, false)]);
        assert_eq!(out, vec![Some(3)]);
    }

    #[test]
    fn ties_break_by_slot_then_contact() {
        let threats = [threat(7, false, false), threat(4, false, false)];
        // The same distance to both: the lower contact comes first, and the lower slot takes it
        let s = [seeker(3, &[(7, 500.0), (4, 500.0)], None), seeker(1, &[(7, 500.0), (4, 500.0)], None)];
        let out = assign(&s, &threats);
        assert_eq!(out, vec![Some(7), Some(4)]);
        // And the same each time, whichever way round the threats come
        let flipped = [threats[1], threats[0]];
        assert_eq!(assign(&s, &flipped), out);
    }

    #[test]
    fn a_terrorist_faces_by_his_own_yaw_which_is_a_players_negated() {
        // At the origin facing +z (yaw 0), a member straight ahead is faced, one behind is not
        assert!(faces(0.0, [0.0; 3], [0.0, 0.0, 500.0], FACING_CONE));
        assert!(!faces(0.0, [0.0; 3], [0.0, 0.0, -500.0], FACING_CONE));
        // A terrorist's yaw 90 faces +x, and -90 faces -x
        assert!(faces(90.0, [0.0; 3], [500.0, 0.0, 0.0], AIMING_CONE) && !faces(90.0, [0.0; 3], [-500.0, 0.0, 0.0], AIMING_CONE));
        assert!(faces(-90.0, [0.0; 3], [-500.0, 0.0, 0.0], AIMING_CONE));
        // The cones
        assert!(faces(0.0, [0.0; 3], [100.0, 0.0, 500.0], AIMING_CONE) && !faces(0.0, [0.0; 3], [300.0, 0.0, 500.0], AIMING_CONE));
        assert!(faces(0.0, [0.0; 3], [300.0, 0.0, 500.0], FACING_CONE));
        // Across the wrap at 180
        assert!(faces(179.0, [0.0; 3], [-10.0, 0.0, -500.0], AIMING_CONE));
    }
}
