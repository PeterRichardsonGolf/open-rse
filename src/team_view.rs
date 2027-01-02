//! What a player's screen says of the teams: his own team's order, rules and men, and what each other team does.
//!
//! Alone the game makes it from its squad each frame. In a game several play the squad is the server's, which sends each player the
//! one of his own team (par+: splitscreen), so that both are drawn by the same code.
use anyhow::{Result, bail, ensure};

use crate::bytes::{Reader, Writer};
use crate::hud_modern::{order_text, own_code, state_word};
use crate::plan::{RoeMode, RoeSpeed};
use crate::sim::{MOST_MEN, Sim, squad::Squad};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TeamView {
    /// The team's number in the plan, which sets its colour
    pub number: u32,
    /// The name of the man the view is of, when he has one
    pub operator: Option<String>,
    pub mode: Option<RoeMode>,
    pub speed: Option<RoeSpeed>,
    /// The word of the last order for a while, then that they search, then the go code waited for, then the standing order
    pub order: String,
    /// The word of the last order, while it is shown
    pub caption: Option<String>,
    pub snipers_hold: bool,
    /// His team's men, he among them, in slot order
    pub men: Vec<usize>,
    pub others: Vec<OtherTeam>,
    /// He is down and has no man left to go on as
    pub left_out: bool,
}

/// One of the other teams
#[derive(Clone, Debug, PartialEq)]
pub struct OtherTeam {
    pub number: u32,
    /// What it is doing, in a word
    pub state: String,
    pub men: Vec<usize>,
}

impl TeamView {
    pub fn of(sim: &Sim, squad: &Squad, me: usize) -> TeamView {
        let view = squad.viewed(me);
        let lines = squad.team_lines(sim, me);
        // Of a team a player leads among others, the word is its own; else it is the one player's
        let teller = if squad.led_by(me).is_some() { view } else { squad };
        let caption = teller.order_caption(sim.time).map(str::to_string);
        let men = squad.other_team_slots(me);
        TeamView {
            number: view.team.number,
            operator: Some(squad.name_of(me)).filter(|n| !n.starts_with("Member ")),
            mode: Some(view.mode()),
            speed: Some(view.speed()),
            order: caption.clone().or_else(|| lines.iter().find(|l| l.player && l.step == "search").map(|l| l.action.clone())).or_else(|| own_code(&lines)).unwrap_or_else(|| order_text(view.order()).to_string()),
            caption,
            snipers_hold: !squad.sniper_control(),
            men: squad.team_slots(me),
            others: lines.iter().filter(|l| !l.player).map(|l| OtherTeam {
                number: l.number,
                state: state_word(l),
                men: men.iter().find(|(n, _)| *n == l.number).map(|(_, m)| m.clone()).unwrap_or_default(),
            }).collect(),
            left_out: squad.left_out(sim, me),
        }
    }

    pub fn write(&self, w: &mut Writer) {
        w.varint(self.number);
        words(w, self.operator.as_deref());
        w.u8(self.mode.map_or(0, |m| match m { RoeMode::Engage => 1, RoeMode::SilentEngage => 2, RoeMode::Recon => 3, RoeMode::Escort => 4 }));
        w.u8(self.speed.map_or(0, |s| match s { RoeSpeed::Normal => 1, RoeSpeed::Blitz => 2, RoeSpeed::Cautious => 3 }));
        w.string(&self.order);
        words(w, self.caption.as_deref());
        w.bool(self.snipers_hold);
        men(w, &self.men);
        w.u8(self.others.len() as u8);
        for t in &self.others {
            w.varint(t.number);
            w.string(&t.state);
            men(w, &t.men);
        }
        w.bool(self.left_out);
    }

    pub fn read(r: &mut Reader) -> Result<TeamView> {
        Ok(TeamView {
            number: r.varint()?,
            operator: read_words(r)?,
            mode: match r.u8()? { 0 => None, 1 => Some(RoeMode::Engage), 2 => Some(RoeMode::SilentEngage), 3 => Some(RoeMode::Recon), 4 => Some(RoeMode::Escort), b => bail!("no such rules as {b}") },
            speed: match r.u8()? { 0 => None, 1 => Some(RoeSpeed::Normal), 2 => Some(RoeSpeed::Blitz), 3 => Some(RoeSpeed::Cautious), b => bail!("no such speed as {b}") },
            order: r.string()?,
            caption: read_words(r)?,
            snipers_hold: r.bool()?,
            men: read_men(r)?,
            others: {
                let n = r.u8()? as usize;
                ensure!(n <= MOST_MEN, "too many teams");
                (0..n).map(|_| Ok(OtherTeam { number: r.varint()?, state: r.string()?, men: read_men(r)? })).collect::<Result<_>>()?
            },
            left_out: r.bool()?,
        })
    }
}

/// Words that may be none
fn words(w: &mut Writer, s: Option<&str>) {
    w.bool(s.is_some());
    if let Some(s) = s {
        w.string(s);
    }
}

fn read_words(r: &mut Reader) -> Result<Option<String>> {
    Ok(if r.bool()? { Some(r.string()?) } else { None })
}

fn men(w: &mut Writer, slots: &[usize]) {
    w.u8(slots.len() as u8);
    for &s in slots {
        w.u8(s as u8);
    }
}

fn read_men(r: &mut Reader) -> Result<Vec<usize>> {
    let n = r.u8()? as usize;
    ensure!(n <= MOST_MEN, "too many men");
    let slots: Vec<usize> = (0..n).map(|_| Ok(r.u8()? as usize)).collect::<Result<_>>()?;
    ensure!(slots.iter().all(|&s| s < MOST_MEN), "no such man");
    Ok(slots)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_back_as_it_was_written_and_a_man_who_cannot_be_is_refused() {
        let full = TeamView {
            number: 2, operator: Some("ANN".into()), mode: Some(RoeMode::Escort), speed: Some(RoeSpeed::Blitz), order: "HOLDING".into(), caption: Some("ALL HOLD".into()),
            snipers_hold: true, men: vec![0, 3], others: vec![OtherTeam { number: 1, state: "WAIT-A".into(), men: vec![1] }, OtherTeam { number: 3, state: String::new(), men: vec![] }], left_out: true,
        };
        let bytes = |v: &TeamView| { let mut w = Writer::new(); v.write(&mut w); w.0 };
        for v in [full.clone(), TeamView::default()] {
            assert_eq!(TeamView::read(&mut Reader::new(&bytes(&v))).unwrap(), v);
        }
        let wrong = TeamView { men: vec![MOST_MEN], ..full };
        assert!(TeamView::read(&mut Reader::new(&bytes(&wrong))).is_err());
    }
}
