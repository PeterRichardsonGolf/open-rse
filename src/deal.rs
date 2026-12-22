//! What each operative carries, wears and is called as a game played alone starts: the plan's
//! kits, grenades, items and armour, uniforms and names. The game deals them so, and so does
//! `rrlab campaign` (`score::live_mission_game`), so that the lab plays what the game plays.

use std::path::Path;

use crate::equipment::GrenadeDef;
use crate::sim::Sim;
use crate::sim::squad::Squad;
use crate::weapon::Weapon;
use std::rc::Rc;

/// What draws what is dealt: the guns and grenades carried, and the operatives once dressed. A
/// game with nothing drawn (the lab) passes none.
pub trait Loads {
    fn load_carried(&mut self, guns: &[(Rc<Weapon>, u32)]);
    fn load_gear(&mut self, grenades: &[(Rc<GrenadeDef>, u32)]);
    /// The operatives dressed in their plan's uniforms, with the actors whose faces they wear
    fn dressed(&mut self, characters: &Option<crate::sim::characters::Characters>, faces: &[(usize, crate::actor::Actor)]);
}

/// The plan's kit for the player in the hand, and the grenades and items among their equipment.
/// `assets`, what draws them, is none where nothing is drawn. `ammo` is a scripted short magazine.
pub fn player(sim: &mut Sim, mut assets: Option<&mut dyn Loads>, me: usize, plan: Option<&crate::plan::Start>, ammo: Option<u32>) {
    if let Some(kit) = plan.and_then(|s| s.kits.get(s.place)) {
        let guns = crate::weapon::read_kit(Path::new("data/kit"), kit);
        if !guns.is_empty() {
            if let Some(a) = assets.as_deref_mut() {
                a.load_carried(&guns);
            }
            sim.arm(me, &guns);
            if let Some(ammo) = ammo {
                sim.players[me].ammo = ammo;
            }
        }
    }
    if let Some(gear) = plan.and_then(|s| s.gear.get(s.place)) {
        let grenades = crate::equipment::read_grenades(Path::new("data/kit"), gear);
        if let Some(a) = assets.as_deref_mut() {
            a.load_gear(&grenades);
        }
        sim.equip(me, &grenades);
        sim.wear(me, crate::equipment::read_armor(Path::new("data/kit"), gear).unwrap_or_default());
        sim.give_items(me, &crate::equipment::read_items(Path::new("data/kit"), gear));
        sim.set_item_order(me, crate::equipment::item_order(Path::new("data/kit"), gear));
    }
}

/// What the team carries and wears, and what it is called, once it is enlisted: the plan's names
/// (also when started away from the insertion), kits and grenades for the team and the other
/// teams, uniforms with the operatives' own faces, then the names the game says them by.
/// `kits` is the plan when it applies to kits, `plan` when it applies to uniforms and names.
pub fn team(sim: &mut Sim, mut assets: Option<&mut dyn Loads>, me: usize, squad: &mut Option<Squad>, plan: Option<&crate::plan::Start>, kits: Option<&crate::plan::Start>, inserted: bool) {
    // Started away from the plan's insertion, the team still goes by the plan's names, as it
    // carries the plan's kits
    if let (false, Some(start), Some(squad)) = (inserted, kits, squad.as_mut()) {
        squad.name(me, &start.me);
        let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
        for (slot, name) in slots.iter().zip(start.crew(slots.len() + 1)) {
            squad.name(*slot, &name);
        }
    }
    for (slot, kit) in squad.iter().flat_map(|q| q.members()).map(|m| m.slot).zip(kits.iter().flat_map(|s| s.kits.iter().enumerate().filter(|(k, _)| *k != s.place).map(|(_, k)| k).chain(&s.other_kits))) {
        let guns = crate::weapon::read_kit(Path::new("data/kit"), kit);
        if !guns.is_empty() {
            if let Some(a) = assets.as_deref_mut() {
                a.load_carried(&guns);
            }
            sim.arm(slot, &guns);
        }
    }
    for (slot, gear) in squad.iter().flat_map(|q| q.members()).map(|m| m.slot).zip(kits.iter().flat_map(|s| s.gear.iter().enumerate().filter(|(k, _)| *k != s.place).map(|(_, g)| g).chain(&s.other_gear))) {
        let grenades = crate::equipment::read_grenades(Path::new("data/kit"), gear);
        if let Some(a) = assets.as_deref_mut() {
            a.load_gear(&grenades);
        }
        sim.equip(slot, &grenades);
        sim.wear(slot, crate::equipment::read_armor(Path::new("data/kit"), gear).unwrap_or_default());
        sim.give_items(slot, &crate::equipment::read_items(Path::new("data/kit"), gear));
        sim.set_item_order(slot, crate::equipment::item_order(Path::new("data/kit"), gear));
    }

    // The other teams' operatives carry their own kits and grenades
    if let (Some(sq), Some(start)) = (squad.as_ref(), kits) {
        for team in sq.teams().skip(1) {
            let Some(plan) = start.teams.iter().find(|p| p.number == team.team.number) else { continue };
            for (m, op) in team.members().iter().zip(&plan.members) {
                let guns = crate::weapon::read_kit(Path::new("data/kit"), &op.kit);
                if !guns.is_empty() {
                    if let Some(a) = assets.as_deref_mut() {
                        a.load_carried(&guns);
                    }
                    sim.arm(m.slot, &guns);
                }
                let grenades = crate::equipment::read_grenades(Path::new("data/kit"), &op.gear);
                if let Some(a) = assets.as_deref_mut() {
                    a.load_gear(&grenades);
                }
                sim.equip(m.slot, &grenades);
                sim.wear(m.slot, crate::equipment::read_armor(Path::new("data/kit"), &op.gear).unwrap_or_default());
                sim.give_items(m.slot, &crate::equipment::read_items(Path::new("data/kit"), &op.gear));
                sim.set_item_order(m.slot, crate::equipment::item_order(Path::new("data/kit"), &op.gear));
            }
        }
    }
    // Each operative wears the plan's uniform for them, its most detailed model, with their
    // own face, as the kits are dealt: the player, the team, then the other teams
    let looks: Vec<(usize, &crate::plan::Look)> = plan.map(|start| crate::score::operative_looks(start, me, squad.as_ref())).unwrap_or_default();
    // Who each one is, for the member page: their actor and the name of their kit. One taken from
    // another team to fill the player's has no kit line: what the page says of him is not known.
    let own_mates = plan.map_or(0, |s| s.looks.len().saturating_sub(1));
    let fill_ins: Vec<usize> = squad.iter().flat_map(|q| q.members()).map(|m| m.slot).skip(own_mates).collect();
    if let Some(sq) = squad.as_mut() {
        for (slot, look) in &looks {
            let actor = crate::util::find_named(Path::new("data/actor"), &look.actor).and_then(|a| crate::actor::read(&a).ok());
            if let Some(actor) = actor {
                let kit = if fill_ins.contains(slot) { "" } else { look.kit.as_str() };
                sq.set_actor(*slot, &actor, kit);
                if let Some(p) = sim.players.get_mut(*slot) {
                    p.electronics = actor.electronics;
                    p.demolitions = actor.demolitions;
                }
                // What shapes the elite team's operative, from the actor of his place in the plan
                // (read only under elite)
                sq.set_stats(*slot, crate::sim::brain::skill::Stats::of(&actor));
            }
        }
    }
    // With no team (Lone Wolf) nothing tells the sim of the player's Stealth and Self-control
    // each tick: they come from the actor of his place in the plan here, as a team's would, and his
    // own Leadership, as he leads himself. Only
    // where the plan's kits are dealt: a recording and its replay know neither, and both keep
    // the stats every actor file starts from, so that they agree.
    if squad.is_none() && kits.is_some() {
        let actor = looks.iter().find(|(slot, _)| *slot == me)
            .and_then(|(_, look)| crate::util::find_named(Path::new("data/actor"), &look.actor))
            .and_then(|a| crate::actor::read(&a).ok());
        if let (Some(actor), Some(p)) = (actor, sim.players.get_mut(me)) {
            let st = crate::sim::brain::skill::Stats::of(&actor);
            p.electronics = actor.electronics;
            p.demolitions = actor.demolitions;
            p.operative = Some(crate::sim::original_ai::Operative { stealth: st.stealth, self_control: st.self_control, team: plan.map_or(0, |s| s.team), alert: None, leadership: st.leadership });
        }
    }
    if let (Some(_), Some(chars)) = (plan, sim.characters.as_mut()) {
        let mut faces = Vec::new();
        for (slot, look) in looks {
            if let Some(actor) = chars.dress_player(slot, look) {
                faces.push((slot, actor));
            }
        }
        // Said only where they are drawn (the game); the lab plays quiet
        if let Some(a) = assets.as_deref_mut() {
            println!("{} operatives in their plan's uniforms", chars.worn.len());
            a.dressed(&sim.characters, &faces);
        }
    }
    // Alone, the game names each operative as the team's tags do (the plan's names), so what it
    // says of them (the kill feed, a status line, the results) uses them, and not "PLAYER n"
    if squad.is_some() || plan.is_some() {
        crate::sim::squad::name_operatives(sim, squad.as_ref(), me, plan.map_or("", |s| s.me.as_str()));
    }
}
