//! par+: splitscreen
//! What the players of a game with seats have in their hands and have put down, as a snapshot carries it. Guns, grenades and
//! items are said by their place in the kit of the player's seat, which every machine has from the game's setup.

use anyhow::{Result, ensure};

use crate::bytes::{Reader, Writer};
use crate::equipment::{ChargeKind, DropKind, ItemKind};
use crate::gadget::{Hold, Placed, Puck, Target};
use crate::sim::{MAX_PLAYERS, Sim};
use crate::weapon::Mode;

type V3 = [f32; 3];

/// The bit of the grenade's byte that says none of it is left. Never set before it was sent, so a tape of then reads with some left
const SPENT: u8 = 1 << 7;

/// What a player has in his hands
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hands {
    /// The gun that is out, the item in hand if any, and the grenade that is out or next
    pub gun: u8,
    pub item: Option<u8>,
    pub grenade: u8,
    /// None of that grenade is left: with it out, his hands are empty
    pub spent: bool,
    /// What is left of all he carries, only for the player himself
    pub left: Option<Left>,
}

/// What is left of what a player carries, in the order of his kit
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Left {
    /// Of each gun: the rounds in it, the rounds to spare, and its way of firing
    pub guns: Vec<(u16, u16, u8)>,
    pub grenades: Vec<u8>,
    /// Of each item: how many, and the number of the device of it that is out (0 for none)
    pub items: Vec<(u8, u32)>,
    /// The timed work under way
    pub work: Option<Work>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    pub on: WorkOn,
    pub elapsed: f32,
    pub duration: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorkOn {
    Object(u16),
    Lock(u16),
    /// The item in hand going down there
    PutDown(V3),
}

/// The devices put down, and the doors that are locked
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    pub down: Vec<Device>,
    pub locked: Vec<u16>,
}

/// One device put down
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// Whose it is, and which item of his kit
    pub by: u8,
    pub item: u8,
    pub pos: V3,
    pub normal: V3,
    /// Which way a charge faces, or the front of a device's model points
    pub way: V3,
    pub since: f32,
    pub id: u32,
    pub door: Option<u16>,
}

fn mode_of(code: u8) -> Mode {
    [Mode::Single, Mode::Burst, Mode::Auto, Mode::Safety][code as usize & 3]
}

/// The place in a seat's kit of the first item that `is` it
fn item_of(sim: &Sim, slot: usize, is: impl Fn(&crate::equipment::ItemDef) -> bool) -> Option<u8> {
    sim.seats.get(slot)?.load.items.iter().position(|(d, _)| is(d)).map(|k| k as u8)
}

impl Hands {
    /// A player's hands, or none in a game without seats
    pub fn of(sim: &Sim, slot: usize, own: bool) -> Option<Hands> {
        sim.seats.get(slot)?;
        let p = sim.players.get(slot)?;
        let kit = sim.gadgets.loadout_of(slot);
        let left = own.then(|| Left {
            guns: p.carried().into_iter().zip(&p.arms.held).map(|((ammo, reserve), h)| (ammo as u16, reserve as u16, h.mode as u8)).collect(),
            grenades: p.grenade_counts().into_iter().map(|n| n as u8).collect(),
            items: kit.map_or(Vec::new(), |k| k.items.iter().map(|i| (i.left as u8, i.out.unwrap_or(0))).collect()),
            work: sim.gadgets.hold_of(slot).map(|h| Work {
                on: match &h.target {
                    Target::Object(n) => WorkOn::Object(*n as u16),
                    Target::Lock(n) => WorkOn::Lock(*n as u16),
                    Target::Place { pos, .. } | Target::Drop { pos, .. } => WorkOn::PutDown(*pos),
                },
                elapsed: h.elapsed,
                duration: h.duration,
            }),
        });
        Some(Hands { gun: p.arms.current as u8, item: kit.and_then(|k| k.selected).map(|k| k as u8), grenade: p.gear.current as u8, spent: p.grenades_left == 0, left })
    }

    /// Puts them into a client's game. What his kit has not is left out
    pub fn put(&self, sim: &mut Sim, slot: usize) {
        if sim.seats.get(slot).is_none() || sim.players.get(slot).is_none() {
            return;
        }
        let now = sim.time;
        let p = &mut sim.players[slot];
        if (self.gun as usize) < p.arms.held.len() && p.arms.current != self.gun as usize {
            p.arms.current = self.gun as usize;
            p.arms.draw_until = now + crate::sim::arms::DRAW_SECONDS;
        }
        if (self.grenade as usize) < p.gear.items.len() {
            p.gear.current = self.grenade as usize;
        }
        if self.left.is_none() {
            // Of another only whether there is one matters
            p.grenades_left = if self.spent { 0 } else { p.grenades_left.max(1) };
        }
        if let Some(left) = &self.left {
            for (h, &(ammo, reserve, mode)) in p.arms.held.iter_mut().zip(&left.guns) {
                (h.ammo, h.reserve, h.mode) = (ammo as u32, reserve as u32, mode_of(mode));
            }
            for (i, &n) in p.gear.items.iter_mut().zip(&left.grenades) {
                i.left = n as u32;
            }
        }
        let kit = sim.gadgets.loadout(slot);
        if let Some(left) = &self.left {
            for (i, &(n, out)) in kit.items.iter_mut().zip(&left.items) {
                (i.left, i.out) = (n as u32, (out != 0).then_some(out));
            }
        }
        kit.take_out(self.item.map(|k| k as usize));
        let in_hand = kit.in_hand().map(|i| i.def.clone());
        let hold = self.left.as_ref().and_then(|l| l.work.as_ref()).and_then(|w| {
            let up = [0.0, 1.0, 0.0];
            let target = match w.on {
                WorkOn::Object(n) => Target::Object(n as usize),
                WorkOn::Lock(n) => Target::Lock(n as usize),
                WorkOn::PutDown(pos) => {
                    let def = in_hand?;
                    match def.kind {
                        ItemKind::Charge(kind) => Target::Place { kind, pos, facing: up, normal: up, door: None, record: String::new(), model: def.model.clone() },
                        _ => Target::Drop { kind: def.drop_kind()?, pos, normal: up, model: def.model.clone() },
                    }
                }
            };
            Some(Hold { target, elapsed: w.elapsed, duration: w.duration })
        });
        sim.gadgets.set_hold(slot, hold);
    }

    pub fn write(&self, w: &mut Writer) {
        w.u8(self.gun);
        w.u8(self.item.unwrap_or(u8::MAX));
        w.u8(self.grenade | if self.spent { SPENT } else { 0 });
        w.bool(self.left.is_some());
        let Some(l) = &self.left else { return };
        w.u8(l.guns.len() as u8);
        for &(ammo, reserve, mode) in &l.guns {
            w.varint(ammo as u32);
            w.varint(reserve as u32);
            w.u8(mode);
        }
        w.u8(l.grenades.len() as u8);
        l.grenades.iter().for_each(|&n| w.u8(n));
        w.u8(l.items.len() as u8);
        for &(n, out) in &l.items {
            w.u8(n);
            w.varint(out);
        }
        let Some(work) = &l.work else { return w.u8(0) };
        match work.on {
            WorkOn::Object(n) => { w.u8(1); w.u16(n); }
            WorkOn::Lock(n) => { w.u8(2); w.u16(n); }
            WorkOn::PutDown(at) => { w.u8(3); w.v3(at); }
        }
        w.f32(work.elapsed);
        w.f32(work.duration);
    }

    pub fn read(r: &mut Reader) -> Result<Hands> {
        let (gun, item, grenade) = (r.u8()?, Some(r.u8()?).filter(|&k| k != u8::MAX), r.u8()?);
        let (grenade, spent) = (grenade & !SPENT, grenade & SPENT != 0);
        if !r.bool()? {
            return Ok(Hands { gun, item, grenade, spent, left: None });
        }
        let guns = (0..r.u8()?).map(|_| Ok((r.varint()? as u16, r.varint()? as u16, r.u8()?))).collect::<Result<Vec<_>>>()?;
        ensure!(guns.iter().all(|g| g.2 <= Mode::Safety as u8), "no such way of firing");
        let grenades = (0..r.u8()?).map(|_| r.u8()).collect::<Result<Vec<_>>>()?;
        let items = (0..r.u8()?).map(|_| Ok((r.u8()?, r.varint()?))).collect::<Result<Vec<_>>>()?;
        let on = match r.u8()? {
            0 => None,
            1 => Some(WorkOn::Object(r.u16()?)),
            2 => Some(WorkOn::Lock(r.u16()?)),
            3 => Some(WorkOn::PutDown(r.v3()?)),
            t => anyhow::bail!("no such work as {t}"),
        };
        let work = match on {
            Some(on) => Some(Work { on, elapsed: r.f32()?, duration: r.f32()? }),
            None => None,
        };
        Ok(Hands { gun, item, grenade, spent, left: Some(Left { guns, grenades, items, work }) })
    }
}

impl Devices {
    /// What is down in a game with seats, or none in any other
    pub fn of(sim: &Sim) -> Option<Devices> {
        if sim.seats.is_empty() {
            return None;
        }
        let g = &sim.gadgets;
        let charges = g.placed.iter().filter_map(|c| Some(Device {
            by: c.by as u8, item: item_of(sim, c.by, |d| d.kind == ItemKind::Charge(c.kind))?,
            pos: c.pos, normal: c.normal, way: c.facing, since: c.set_at, id: c.id, door: c.door.map(|d| d as u16),
        }));
        let dropped = g.pucks.iter().filter_map(|u| Some(Device {
            by: u.by as u8, item: item_of(sim, u.by, |d| d.drop_kind() == Some(u.kind))?,
            pos: u.pos, normal: u.normal, way: u.way, since: u.made, id: 0, door: None,
        }));
        Some(Devices { down: charges.chain(dropped).collect(), locked: g.locked.iter().map(|&d| d as u16).collect() })
    }

    pub fn put(&self, sim: &mut Sim) {
        sim.gadgets.locked = self.locked.iter().map(|&d| d as usize).filter(|&d| d < sim.doors.len()).collect();
        sim.gadgets.placed.clear();
        sim.gadgets.pucks.clear();
        for d in &self.down {
            let by = d.by as usize;
            let Some(def) = sim.seats.get(by).and_then(|s| s.load.items.get(d.item as usize)).map(|(def, _)| def.clone()) else { continue };
            let model = def.model.clone();
            match def.kind {
                ItemKind::Charge(kind) => sim.gadgets.placed.push(charge(kind, d, by, def.explosion.clone().unwrap_or_default(), model)),
                _ => {
                    let Some(kind) = def.drop_kind() else { continue };
                    sim.gadgets.pucks.push(dropped(kind, d, by, model));
                }
            }
        }
    }

    pub fn write(&self, w: &mut Writer) {
        w.u8(self.down.len().min(u8::MAX as usize) as u8);
        for d in self.down.iter().take(u8::MAX as usize) {
            w.u8(d.by);
            w.u8(d.item);
            [d.pos, d.normal, d.way].into_iter().for_each(|v| w.v3(v));
            w.f32(d.since);
            w.varint(d.id);
            w.u16(d.door.unwrap_or(u16::MAX));
        }
        w.u16(self.locked.len() as u16);
        self.locked.iter().for_each(|&d| w.u16(d));
    }

    pub fn read(r: &mut Reader) -> Result<Devices> {
        let down = (0..r.u8()?).map(|_| {
            let (by, item, pos, normal, way, since) = (r.u8()?, r.u8()?, r.v3()?, r.v3()?, r.v3()?, r.f32()?);
            ensure!((by as usize) < MAX_PLAYERS && [pos, normal, way].iter().flatten().all(|x| x.is_finite()), "a device of player {by} at {pos:?}");
            Ok(Device { by, item, pos, normal, way, since, id: r.varint()?, door: Some(r.u16()?).filter(|&d| d != u16::MAX) })
        }).collect::<Result<Vec<_>>>()?;
        Ok(Devices { down, locked: (0..r.u16()?).map(|_| r.u16()).collect::<Result<Vec<_>>>()? })
    }
}

/// The server moves a charge with its door, so a client's has no place on the leaf of its own
fn charge(kind: ChargeKind, d: &Device, by: usize, record: String, model: Option<String>) -> Placed {
    Placed { kind, pos: d.pos, facing: d.way, normal: d.normal, door: d.door.map(|i| i as usize), by, record, model, leaf: None, id: d.id, set_at: d.since }
}

fn dropped(kind: DropKind, d: &Device, by: usize, model: Option<String>) -> Puck {
    Puck { kind, pos: d.pos, normal: d.normal, made: d.since, way: d.way, by, model, points: crate::gadget::DEVICE_POINTS, fall: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_and_devices_read_back_from_the_wire() {
        let work = |on| Some(Work { on, elapsed: 0.5, duration: 4.0 });
        let left = |work| Some(Left { guns: vec![(30, 300, 2), (0, 45, 0)], grenades: vec![3, 0], items: vec![(1, 0), (2, 700)], work });
        let hands = [
            Hands::default(),
            Hands { gun: 1, item: Some(0), grenade: 1, spent: true, left: None },
            Hands { gun: 1, item: None, grenade: 0, spent: false, left: left(None) },
            Hands { gun: 0, item: Some(1), grenade: 0, spent: false, left: left(work(WorkOn::Lock(300))) },
            Hands { gun: 0, item: Some(1), grenade: 0, spent: false, left: left(work(WorkOn::Object(2))) },
            Hands { gun: 0, item: Some(1), grenade: 0, spent: false, left: left(work(WorkOn::PutDown([1.0, 2.0, 3.0]))) },
        ];
        for h in hands {
            let mut w = Writer::new();
            h.write(&mut w);
            let mut r = Reader::new(&w.0);
            assert_eq!(Hands::read(&mut r).unwrap(), h);
            assert_eq!(r.left(), 0);
        }
        let one = Device { by: 1, item: 2, pos: [1.0; 3], normal: [0.0, 1.0, 0.0], way: [1.0, 0.0, 0.0], since: 3.0, id: 9, door: Some(4) };
        let d = Devices { down: vec![one.clone(), Device { door: None, id: 0, ..one }], locked: vec![1, 300] };
        let mut w = Writer::new();
        d.write(&mut w);
        assert_eq!(Devices::read(&mut Reader::new(&w.0)).unwrap(), d);
    }
}
