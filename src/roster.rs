//! The roster: every actor in the game, one row each, for the event log, `live.json` and the F2 dump.
//!
//! The data and the original's code call a person in the level an *actor* (`data/actor/*.act`,
//! `TargetActor`, `FollowActor`), and group them in *teams* with a *plan* of steps and rules of
//! engagement (ROE). Our code says players (the operatives, a human or an AI teammate in a
//! `PlayerState` slot) and npcs (terrorists and hostages, in `Sim::npcs`), and calls what drives
//! one a mind (a terrorist's) or a bot (a teammate's). The roster uses the original's words where
//! it has them; the original has no name for what drives an actor, so a row says `ai` (player, squad,
//! plan or hostage). `docs/telemetry.md` has the whole mapping.

use crate::sim::squad::Squad;
use crate::sim::{Sim, Side};

type V3 = [f32; 3];

/// One actor
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// `p3` for the operative in player slot 3, `n7` for character 7 of the level
    pub id: String,
    /// operative, terrorist, hostage, or corpse (a character the plan has lie dead from the start)
    pub kind: &'static str,
    /// The plan's team number, if it is on one
    pub team: Option<u32>,
    /// blue or gold in a team game, else friend (operatives), enemy (terrorists), neutral (hostages)
    pub side: &'static str,
    /// What drives it: `player` (a human), `squad` (a teammate the squad drives), `plan` (a terrorist
    /// following its plan) or `hostage` (a hostage's own following), `none`
    pub ai: &'static str,
    /// The plan it follows: a squad's `team N`, a terrorist's plan or trigger plan
    pub plan: Option<String>,
    /// The plan step under way
    pub step: Option<String>,
    /// What it is told or doing: a squad order, a terrorist's activity, a hostage's care
    pub order: Option<String>,
    pub pos: V3,
    pub room: Option<u32>,
    pub stance: String,
    /// alive, dead
    pub state: &'static str,
    pub hp: f32,
    pub weapon: Option<String>,
    /// Rounds in the magazine and rounds in reserve
    pub ammo: Option<(u32, u32)>,
    /// How an operative's gun is set to fire: single, burst, auto or safety
    pub fire: Option<&'static str>,
    /// The actor it is after or follows (an id)
    pub target: Option<String>,
    /// A terrorist's alertness: Bored, Ready or Alert
    pub alertness: Option<String>,
    /// A terrorist's awareness: 0 none, 1 suspicious, 2 aware
    pub awareness: Option<u8>,
    /// A terrorist's ROE mode, by its word (`defend`, `investigate`, ...)
    pub mode: Option<String>,
}

fn text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn opt(s: &Option<String>) -> String {
    s.as_deref().map_or_else(|| "null".to_string(), text)
}

fn word(debug: String) -> String {
    debug.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("").to_string()
}

impl Row {
    /// One object of JSON. A dead actor's row is short: where it fell and what it was.
    pub fn to_json(&self) -> String {
        let at = format!("[{:.0},{:.0},{:.0}]", self.pos[0], self.pos[1], self.pos[2]);
        let room = self.room.map_or("null".to_string(), |r| r.to_string());
        let team = self.team.map_or("null".to_string(), |t| t.to_string());
        let head = format!("{{\"id\":{},\"kind\":{},\"team\":{team},\"side\":{},\"ai\":{},\"state\":{},\"pos\":{at},\"room\":{room},\"hp\":{:.0}",
            text(&self.id), text(self.kind), text(self.side), text(self.ai), text(self.state), self.hp);
        if self.state == "dead" {
            return format!("{head},\"weapon\":{}}}", opt(&self.weapon));
        }
        let ammo = self.ammo.map_or("null".to_string(), |(m, r)| format!("[{m},{r}]"));
        // A terrorist's mode last, and only on its row: older readers see the fields they knew
        let mode = self.mode.as_deref().map_or(String::new(), |m| format!(",\"mode\":{}", text(m)));
        let fire = self.fire.map_or(String::new(), |f| format!(",\"fire\":{}", text(f)));
        format!("{head},\"plan\":{},\"step\":{},\"order\":{},\"stance\":{},\"weapon\":{},\"ammo\":{ammo},\"target\":{},\"alertness\":{},\"awareness\":{}{mode}{fire}}}",
            opt(&self.plan), opt(&self.step), opt(&self.order), text(&self.stance), opt(&self.weapon), opt(&self.target), opt(&self.alertness),
            self.awareness.map_or("null".to_string(), |a| a.to_string()))
    }

    /// One line for the F2 dump
    pub fn line(&self) -> String {
        let mut t = format!("{} {} {}{} ai={} {} at ({:.0}, {:.0}, {:.0}) room {} hp {:.0}", self.id, self.kind, self.side,
            self.team.map_or(String::new(), |n| format!(" team {n}")), self.ai, self.state, self.pos[0], self.pos[1], self.pos[2],
            self.room.map_or("?".to_string(), |r| r.to_string()), self.hp);
        if self.state == "dead" {
            return t;
        }
        t += &format!(", {}", self.stance);
        for (k, v) in [("plan", &self.plan), ("step", &self.step), ("order", &self.order), ("weapon", &self.weapon), ("target", &self.target), ("alertness", &self.alertness)] {
            if let Some(v) = v {
                t += &format!(", {k} {v}");
            }
        }
        if let Some((m, r)) = self.ammo {
            t += &format!(", ammo {m}/{r}");
        }
        if let Some(f) = self.fire {
            t += &format!(", fire {f}");
        }
        if let Some(a) = self.awareness {
            t += &format!(", awareness {a}");
        }
        if let Some(m) = &self.mode {
            t += &format!(", mode {m}");
        }
        t
    }
}

/// Every actor: the operatives of the player slots that are in use, then the level's characters
pub fn rows(sim: &Sim, squad: Option<&Squad>, me: usize) -> Vec<Row> {
    let mut out = Vec::new();
    // Each team's step, made once: the player's team first, which counts the player
    let teams: Vec<(&Squad, String)> = squad.map(|s| s.teams().enumerate().map(|(k, t)| (t, t.line(sim, (k == 0).then_some(me)).step)).collect()).unwrap_or_default();
    for (slot, p) in sim.players.iter().enumerate().filter(|(_, p)| p.active) {
        let member_of = teams.iter().find(|(t, _)| t.members().iter().any(|m| m.slot == slot));
        let own = teams.first().filter(|_| slot == me);
        let team_squad = own.or(member_of).map(|(t, _)| *t);
        let member = member_of.and_then(|(t, _)| t.members().iter().find(|m| m.slot == slot));
        let ai = if slot == me { "player" } else if member.is_some() { "squad" } else if squad.is_none() { "player" } else { "none" };
        let step = own.or(member_of).map(|(_, s)| s.clone());
        let state = if p.respawn_at.is_some() { "dead" } else { "alive" };
        out.push(Row {
            id: format!("p{slot}"),
            kind: "operative",
            // The stand-in team of an observing player has no number of a plan's team (`u32::MAX`)
            team: team_squad.map(|t| t.team.number).filter(|&n| n != u32::MAX),
            side: match p.side { Some(Side::Blue) => "blue", Some(Side::Gold) => "gold", None => "friend" },
            ai,
            plan: team_squad.filter(|t| t.team.number != u32::MAX).map(|t| format!("team {}", t.team.number)),
            step,
            order: match (member, team_squad) {
                (Some(m), Some(t)) => Some(format!("{} {}", crate::live::order_name(t.order()), word(format!("{:?}", m.doing)))),
                (None, Some(t)) if slot == me => Some(crate::live::order_name(t.order()).to_string()),
                _ => None,
            },
            pos: p.player.pos,
            room: p.current_room.map(|r| r as u32),
            stance: if p.player.crouched { "crouch" } else { "stand" }.to_string(),
            state,
            hp: p.hp,
            weapon: p.arms.weapon().map(|w| if w.file.is_empty() { w.id.clone() } else { w.file.clone() }).or_else(|| Some("default".to_string())),
            ammo: Some((p.ammo, p.reserve)),
            fire: Some(p.arms.mode().unwrap_or(p.arms.bare).word()),
            target: member.and_then(|m| m.target()).map(|i| format!("n{i}")),
            alertness: None,
            awareness: None,
            mode: None,
        });
    }
    let cares: std::collections::HashMap<usize, crate::sim::rules::Care> = sim.rules.as_ref().map(|r| r.hostages.iter().map(|h| (h.npc, h.care)).collect()).unwrap_or_default();
    for (i, n) in sim.npcs.iter().enumerate() {
        let feet = [n.pos[0], n.floor, n.pos[2]];
        let role = sim.rules.as_ref().and_then(|r| r.roles.get(i)).copied();
        let weapon = n.weapon.and_then(|w| sim.characters.as_ref()?.weapons.get(w)).map(|w| w.0.trim_end_matches(".wpn").to_string());
        let dead = n.health.is_dead();
        let room = sim.rooms_of(feet).first().copied();
        let stance = if n.aiming && n.mind.as_ref().is_some_and(|m| crate::sim::terrorist::kneels(n.stance) || m.covering) { "kneel".to_string() } else { n.stance.map_or("stand".to_string(), |s| format!("{s:?}").to_lowercase()) };
        let base = Row {
            id: format!("n{i}"), kind: "hostage", team: None, side: "neutral", ai: "hostage", plan: None, step: None, order: None, pos: feet, room, stance,
            state: if dead { "dead" } else { "alive" }, hp: n.health.hp, weapon, ammo: None, fire: None, target: None, alertness: None, awareness: None, mode: None,
        };
        let row = match (&n.mind, role) {
            (Some(m), _) => {
                let active = m.active.and_then(|k| m.orders.reactions.get(k)).map_or("main".to_string(), |r| r.name.clone());
                let step = m.route().get(m.step).map(|s| format!("{}:{}", m.step, word(format!("{s:?}")))).unwrap_or_else(|| format!("{}:end", m.step));
                let activity = match m.doing {
                    Some(d) => word(format!("{d:?}")).to_lowercase(),
                    None if m.stunned_for(sim.time).is_some() => "stunned".to_string(),
                    None if m.reload_until.is_some() => "reload".to_string(),
                    None if n.aiming => "aim".to_string(),
                    None if m.covering => "cover".to_string(),
                    None if n.walking => "walk".to_string(),
                    None => "hold".to_string(),
                };
                Row {
                    kind: "terrorist", team: Some(m.team as u32), side: "enemy", ai: "plan", plan: Some(active), step: Some(step), order: Some(activity),
                    ammo: Some((m.ammo, m.magazines * m.magazine)), target: m.target.map(|t| format!("p{t}")).or_else(|| m.prey.map(|i| format!("n{i}"))),
                    alertness: Some(format!("{:?}", m.alertness)), awareness: Some(m.awareness),
                    mode: crate::mission::MODE_WORDS.get(m.roe.0 as usize).map(|w| w.to_string()), ..base
                }
            }
            (None, Some(crate::sim::rules::Role::Corpse)) => Row { kind: "corpse", ai: "none", ..base },
            (None, _) => {
                let care = cares.get(&i).copied();
                let (order, target) = match care {
                    Some(crate::sim::rules::Care::Waiting) => (Some("waiting".to_string()), None),
                    Some(crate::sim::rules::Care::Following(s)) => (Some("following".to_string()), Some(format!("p{s}"))),
                    Some(crate::sim::rules::Care::Taken(t)) => (Some("escorted".to_string()), Some(format!("c{t}"))),
                    Some(crate::sim::rules::Care::Staying) => (Some("staying".to_string()), None),
                    Some(crate::sim::rules::Care::Out) => (Some("out".to_string()), None),
                    None => (None, None),
                };
                Row { order, target, ..base }
            }
        };
        out.push(row);
    }
    out
}

/// The `roster` event: every actor at game time `t`, one line of JSON
pub fn snapshot_json(t: f32, me: usize, rows: &[Row]) -> String {
    format!("{{\"t\":{t:.2},\"event\":\"roster\",\"me\":\"p{me}\",\"actors\":[{}]}}", rows.iter().map(Row::to_json).collect::<Vec<_>>().join(","))
}

/// The actors as a JSON array, for `live.json`
pub fn array_json(rows: &[Row]) -> String {
    format!("[{}]", rows.iter().map(Row::to_json).collect::<Vec<_>>().join(","))
}

/// A short name for an actor in the kill feed: an operative's plan name, a terrorist, a hostage
pub fn name_of(sim: &Sim, squad: Option<&Squad>, who: crate::eventlog::Actor) -> String {
    use crate::eventlog::Actor;
    match who {
        // With no team (Lone Wolf, a server's game), the name the game has for them
        Actor::Player(s) => squad.map_or_else(|| sim.name_of(sim.occupant(s)), |q| q.name_of(s)),
        Actor::Npc(i) => match sim.npcs.get(i) {
            Some(n) if n.mind.is_some() => if n.name.is_empty() { "terrorist".to_string() } else { format!("terrorist {}", n.name) },
            Some(n) => if n.name.is_empty() { "hostage".to_string() } else { format!("hostage {}", n.name) },
            None => "?".to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::characters::Npc;
    use crate::sim::terrorist::Mind;

    fn sim() -> (Sim, usize) {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        let me = sim.add_player([100.0, 0.0, 200.0]).unwrap();
        (sim, me)
    }

    #[test]
    fn every_actor_gets_a_row_with_its_kind_ai_and_state() {
        let (mut sim, me) = sim();
        sim.npcs.push(Npc { mind: Some(Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3)), pos: [10.0, 5.0, 20.0], floor: 5.0, ..Npc::default() });
        sim.npcs.push(Npc { pos: [1.0, 2.0, 3.0], floor: 2.0, ..Npc::default() });
        let r = rows(&sim, None, me);
        let kinds: Vec<_> = r.iter().map(|r| (r.id.as_str(), r.kind, r.ai)).collect();
        let first = sim.npcs.len() - 2;
        assert!(kinds.contains(&("p0", "operative", "player")), "{kinds:?}");
        assert!(kinds.contains(&(format!("n{first}").as_str(), "terrorist", "plan")), "{kinds:?}");
        assert!(kinds.contains(&(format!("n{}", first + 1).as_str(), "hostage", "hostage")), "{kinds:?}");
        let t = r.iter().find(|r| r.kind == "terrorist").unwrap();
        assert_eq!((t.side, t.alertness.as_deref(), t.awareness), ("enemy", Some("Alert"), Some(0)));
        assert_eq!(t.ammo.map(|a| a.0), Some(30));
        let h = r.iter().find(|r| r.kind == "hostage").unwrap();
        assert_eq!((h.side, h.pos), ("neutral", [1.0, 2.0, 3.0]));
    }

    // A terrorist's row says the ROE mode it runs, by the mode's word; others have none
    #[test]
    fn a_terrorists_row_carries_its_roe_mode() {
        let (mut sim, me) = sim();
        for mode in [5u8, 4] {
            let mut mind = Mind::new(crate::mission::Alertness::Ready, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
            mind.roe.0 = mode;
            sim.npcs.push(Npc { mind: Some(mind), pos: [10.0, 5.0, 20.0], floor: 5.0, ..Npc::default() });
        }
        let r = rows(&sim, None, me);
        let modes: Vec<Option<&str>> = r.iter().filter(|r| r.kind == "terrorist").map(|r| r.mode.as_deref()).collect();
        assert_eq!(&modes[modes.len() - 2..], [Some("defend"), Some("investigate")]);
        assert!(r.iter().filter(|r| r.kind == "operative").all(|r| r.mode.is_none()));
        let defender = r.iter().rev().nth(1).unwrap();
        assert!(defender.to_json().ends_with(",\"mode\":\"defend\"}"), "{}", defender.to_json());
        assert!(defender.line().ends_with(", mode defend"), "{}", defender.line());
    }

    // A dead terrorist, its mind kept, and a hostage have no mode in their rows, JSON or F2
    #[test]
    fn a_dead_terrorist_and_a_hostage_have_no_mode() {
        let (mut sim, me) = sim();
        let mut mind = Mind::new(crate::mission::Alertness::Ready, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
        mind.roe.0 = 5;
        let mut dead = Npc { mind: Some(mind), pos: [10.0, 5.0, 20.0], floor: 5.0, ..Npc::default() };
        dead.health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        sim.npcs.push(dead);
        sim.npcs.push(Npc { pos: [1.0, 2.0, 3.0], floor: 2.0, ..Npc::default() });
        let r = rows(&sim, None, me);
        let (body, hostage) = (&r[r.len() - 2], &r[r.len() - 1]);
        assert_eq!((body.kind, body.state, hostage.kind), ("terrorist", "dead", "hostage"));
        for row in [body, hostage] {
            assert!(!row.to_json().contains("\"mode\""), "{}", row.to_json());
            assert!(!row.line().contains("mode"), "{}", row.line());
        }
    }

    #[test]
    fn an_operatives_row_says_how_his_gun_is_set_to_fire() {
        let (mut sim, me) = sim();
        for (mode, word) in [(crate::weapon::Mode::Single, "single"), (crate::weapon::Mode::Auto, "auto")] {
            sim.players[me].arms.held.clear();
            sim.players[me].arms.bare = mode;
            let row = rows(&sim, None, me).remove(0);
            assert!(row.line().contains(&format!(", fire {word}")), "{}", row.line());
            assert!(row.to_json().contains(&format!("\"fire\":\"{word}\"")), "{}", row.to_json());
        }
    }

    #[test]
    fn a_row_is_json_and_a_line_and_a_dead_one_is_short() {
        let row = Row {
            id: "n4".into(), kind: "terrorist", team: Some(2), side: "enemy", ai: "plan", plan: Some("main".into()), step: Some("3:MoveTo".into()), order: Some("aim".into()),
            pos: [10.4, 5.0, -20.6], room: Some(12), stance: "stand".into(), state: "alive", hp: 80.0, weapon: Some("mp5".into()), ammo: Some((12, 60)), fire: None,
            target: Some("p0".into()), alertness: Some("Alert".into()), awareness: Some(2), mode: None,
        };
        assert_eq!(row.to_json(), "{\"id\":\"n4\",\"kind\":\"terrorist\",\"team\":2,\"side\":\"enemy\",\"ai\":\"plan\",\"state\":\"alive\",\"pos\":[10,5,-21],\"room\":12,\"hp\":80,\"plan\":\"main\",\"step\":\"3:MoveTo\",\"order\":\"aim\",\"stance\":\"stand\",\"weapon\":\"mp5\",\"ammo\":[12,60],\"target\":\"p0\",\"alertness\":\"Alert\",\"awareness\":2}");
        assert!(row.line().starts_with("n4 terrorist enemy team 2 ai=plan alive at (10, 5, -21) room 12 hp 80, stand, plan main, step 3:MoveTo, order aim, weapon mp5, target p0, alertness Alert, ammo 12/60, awareness 2"), "{}", row.line());
        let dead = Row { state: "dead", hp: 0.0, ..row };
        assert_eq!(dead.to_json(), "{\"id\":\"n4\",\"kind\":\"terrorist\",\"team\":2,\"side\":\"enemy\",\"ai\":\"plan\",\"state\":\"dead\",\"pos\":[10,5,-21],\"room\":12,\"hp\":0,\"weapon\":\"mp5\"}");
        assert_eq!(snapshot_json(1.0, 0, &[dead.clone()]), format!("{{\"t\":1.00,\"event\":\"roster\",\"me\":\"p0\",\"actors\":[{}]}}", dead.to_json()));
        assert_eq!(array_json(&[]), "[]");
    }
}
