//! The orders file `name.orders.json` beside a plan file `name.pln`: the orders the plan file has
//! no words for, with each placed point's id. It names the plan file it belongs to by a check sum;
//! when another program changed that file, orders whose point is still at the same place are kept
//! and the others are given back as lost.
//!
//! The two files change one after the other. While they do, `name.before.orders` holds the orders the
//! plan file on disk belongs with, so a write that stops part way leaves the old pair to be read.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::orders::{Kept, Lost, Order, PlanDoc, PlanPoint, PointId, Target, Trigger, What, Who};
use super::write::{self, number, Action};
use super::Plan;
use crate::campaign_save::write_atomic;
use crate::results_file::json::{self, Value};

type V3 = [f32; 3];

/// The file's format; a newer version adds only kinds and fields within it
pub const FORMAT: u32 = 1;

/// The largest orders file read
pub const MOST_BYTES: u64 = 4 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Damaged(&'static str),
    Newer,
    TooLarge,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub doc: PlanDoc,
    /// The orders file there could not be read; `save` moves it aside and does not write over it
    pub problem: Option<Error>,
}

pub fn path_of(pln: &Path) -> PathBuf {
    pln.with_extension("orders.json")
}

/// The most teams, points of all teams and orders at a point an orders file may hold
const MOST_TEAMS: u32 = 4;
const MOST_POINTS: usize = MOST_TEAMS as usize * crate::plan::edit::MOST_POINTS;
pub const MOST_ORDERS: usize = 6;
/// The longest object name read
const MOST_NAME: usize = 64;

const KINDS: [(What, &str); 13] = [
    (What::Flashbang, "flashbang"),
    (What::Frag, "frag"),
    (What::Breach, "breach"),
    (What::ClearRoom, "clear_room"),
    (What::Snipe, "snipe"),
    (What::Cover, "cover"),
    (What::Defend, "defend"),
    (What::Object, "object"),
    (What::Wait, "wait"),
    (What::Look, "look"),
    (What::OpenDoor, "open_door"),
    (What::ShootLock, "shoot_lock"),
    (What::Search, "search"),
];

fn check_sum(pln: &[u8]) -> String {
    format!("{:016x}", crate::buildid::fnv(&[pln]))
}

fn place(p: V3) -> String {
    format!("[{},{},{}]", number(p[0]), number(p[1]), number(p[2]))
}

/// A place as both files write it
fn written(p: V3) -> [String; 3] {
    p.map(number)
}

fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => out += &format!("\\u{:04x}", u32::from(c)),
            c => out.push(c),
        }
    }
    out + "\""
}

fn trigger_text(t: Trigger) -> String {
    match t {
        Trigger::Now => "{\"on\":\"now\"}".into(),
        Trigger::Never => "{\"on\":\"never\"}".into(),
        Trigger::GoCode(c) => format!("{{\"on\":\"code\",\"code\":{c}}}"),
        Trigger::Seconds(s) => format!("{{\"on\":\"time\",\"seconds\":{s}}}"),
        Trigger::After { team, point, order, delay } => {
            let order = order.map(|o| format!(",\"order\":{o}")).unwrap_or_default();
            format!("{{\"on\":\"after\",\"team\":{team},\"point\":{point}{order},\"delay\":{delay}}}")
        }
        Trigger::Clear { seconds } => format!("{{\"on\":\"clear\",\"seconds\":{seconds}}}"),
        Trigger::Meet(n) => format!("{{\"on\":\"meet\",\"point\":{n}}}"),
    }
}

fn order_text(k: &Kept) -> String {
    let o = match k {
        Kept::Unknown { raw, .. } => return raw.clone(),
        Kept::Known(o) => o,
    };
    let kind = KINDS.iter().find(|(w, _)| *w == o.what).map_or("", |(_, n)| n);
    let mut s = format!("{{\"kind\":\"{kind}\",\"start\":{}", trigger_text(o.start));
    if let Some(end) = o.end {
        s += &format!(",\"end\":{}", trigger_text(end));
    }
    match &o.target {
        Target::None => {}
        Target::Door(p) => s += &format!(",\"target\":{{\"door\":{}}}", place(*p)),
        Target::Spot(p) => s += &format!(",\"target\":{{\"spot\":{}}}", place(*p)),
        Target::Object(name) => s += &format!(",\"target\":{{\"object\":{}}}", quoted(name)),
    }
    if let Who::Place(n) = o.who {
        s += &format!(",\"who\":{n}");
    }
    s + ",\"must\":false}"
}

fn orders_text<'a>(orders: impl IntoIterator<Item = &'a Kept>) -> String {
    format!("[{}]", orders.into_iter().map(order_text).collect::<Vec<_>>().join(","))
}

/// The orders file's text for `doc` and the plan file's bytes
pub fn text(doc: &PlanDoc, pln: &[u8]) -> String {
    let mut points = Vec::new();
    for r in &doc.routes {
        for (n, p) in r.points.iter().filter(|p| !p.route).enumerate() {
            points.push(format!("{{\"team\":{},\"n\":{n},\"id\":{},\"at\":{},\"orders\":{}}}", r.team, p.id, place(p.at), orders_text(&p.orders)));
        }
    }
    let lost: Vec<String> = doc.lost.iter().map(|l| format!("{{\"team\":{},\"at\":{},\"orders\":{}}}", l.team, place(l.at), orders_text([&l.order]))).collect();
    format!("{{\"format\":{FORMAT},\"pln\":\"{}\",\"next\":{},\n\"points\":[{}],\n\"lost\":[{}]}}\n", check_sum(pln), doc.next, points.join(",\n"), lost.join(",\n"))
}

/// A whole number from 0 to `most`
fn whole(v: Option<&Value>, most: u32) -> Option<u32> {
    let n = v?.num()?;
    (n.fract() == 0.0 && (0.0..=f64::from(most)).contains(&n)).then_some(n as u32)
}

fn read_place(v: Option<&Value>) -> Option<V3> {
    let [x, y, z] = v?.arr()? else { return None };
    let n = |v: &Value| v.num().map(|n| n as f32).filter(|n| n.is_finite());
    Some([n(x)?, n(y)?, n(z)?])
}

/// Whether an object has no field but these
fn only(v: &Value, keys: &[&str]) -> bool {
    matches!(v, Value::Obj(kv) if kv.iter().all(|(k, _)| keys.contains(&k.as_str())))
}

/// A trigger; `Ok(None)` when it is a newer version's
fn read_trigger(v: &Value) -> Result<Option<Trigger>, Error> {
    let bad = Error::Damaged("a trigger");
    let on = v.get("on").and_then(Value::str).ok_or(bad.clone())?;
    let num = |key: &str, most: u32| whole(v.get(key), most).ok_or(bad.clone());
    let seconds = || num("seconds", u16::MAX.into()).map(|s| s as u16);
    let (keys, t): (&[&str], Trigger) = match on {
        "now" => (&["on"], Trigger::Now),
        "never" => (&["on"], Trigger::Never),
        "code" => (&["on", "code"], Trigger::GoCode(num("code", 3)? as u8)),
        "time" => (&["on", "seconds"], Trigger::Seconds(seconds()?)),
        "clear" => (&["on", "seconds"], Trigger::Clear { seconds: seconds()? }),
        "meet" => match num("point", 9)? {
            0 => return Err(bad),
            n => (&["on", "point"], Trigger::Meet(n as u8)),
        },
        "after" => {
            let order = match v.get("order") {
                Some(_) => Some(num("order", MOST_ORDERS as u32 - 1)? as u8),
                None => None,
            };
            let t = Trigger::After { team: num("team", MOST_TEAMS)?, point: num("point", u32::MAX)?, order, delay: num("delay", u16::MAX.into())? as u16 };
            (&["on", "team", "point", "order", "delay"], t)
        }
        _ => return Ok(None),
    };
    Ok(only(v, keys).then_some(t))
}

/// A target; `Ok(None)` when it is a newer version's
fn read_target(v: Option<&Value>) -> Result<Option<Target>, Error> {
    let bad = Error::Damaged("a target");
    let Some(v) = v else { return Ok(Some(Target::None)) };
    let Value::Obj(kv) = v else { return Err(bad) };
    let [(key, value)] = kv.as_slice() else { return Ok(None) };
    Ok(Some(match key.as_str() {
        "door" => Target::Door(read_place(Some(value)).ok_or(bad)?),
        "spot" => Target::Spot(read_place(Some(value)).ok_or(bad)?),
        "object" => {
            // The name goes into a quoted field of the plan file's line
            let name = value.str().filter(|s| s.chars().count() <= MOST_NAME && !s.chars().any(|c| c.is_control() || c == '"')).ok_or(bad)?;
            Target::Object(name.to_string())
        }
        _ => return Ok(None),
    }))
}

/// A known order; `Ok(None)` when a kind, trigger, target or field is a newer version's
fn read_known(v: &Value) -> Result<Option<Order>, Error> {
    let kind = v.get("kind").and_then(Value::str).ok_or(Error::Damaged("an order"))?;
    let Some(&(what, _)) = KINDS.iter().find(|(_, n)| *n == kind) else { return Ok(None) };
    if !only(v, &["kind", "start", "end", "target", "who", "must"]) {
        return Ok(None);
    }
    let Some(start) = v.get("start") else { return Ok(None) };
    let Some(start) = read_trigger(start)? else { return Ok(None) };
    let end = match v.get("end") {
        Some(end) => match read_trigger(end)? {
            Some(end) => Some(end),
            None => return Ok(None),
        },
        None => None,
    };
    let Some(target) = read_target(v.get("target"))? else { return Ok(None) };
    let who = match v.get("who") {
        Some(n) => Who::Place(whole(Some(n), crate::plan::MOST_TEAM_SIZE as u32 - 1).ok_or(Error::Damaged("an order"))? as u8),
        None => Who::Team,
    };
    Ok(Some(Order { what, target, start, end, who }))
}

fn read_orders(raw: &str) -> Result<Vec<Kept>, Error> {
    let items = json::items(raw).ok_or(Error::Damaged("an order"))?;
    if items.len() > MOST_ORDERS {
        return Err(Error::Damaged("too many orders at a point"));
    }
    items.into_iter().map(|raw| {
        let v = json::parse(raw).filter(|v| matches!(v, Value::Obj(_))).ok_or(Error::Damaged("an order"))?;
        Ok(match read_known(&v)? {
            Some(o) => Kept::Known(o),
            None => Kept::Unknown { raw: raw.to_string(), must: v.get("must").and_then(Value::bool).unwrap_or(false) },
        })
    }).collect()
}

/// A point or a lost entry of the file
struct Entry {
    team: u32,
    n: usize,
    id: PointId,
    at: V3,
    orders: Vec<Kept>,
}

fn read_entry(raw: &str, lost: bool) -> Result<Entry, Error> {
    let bad = Error::Damaged("a point");
    let fields = json::fields(raw).ok_or(bad.clone())?;
    let raw_of = |key: &str| fields.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
    let value = |key: &str| raw_of(key).and_then(json::parse);
    let team = whole(value("team").as_ref(), MOST_TEAMS).ok_or(bad.clone())?;
    let (n, id) = if lost {
        (0, 0)
    } else {
        let n = whole(value("n").as_ref(), MOST_POINTS as u32).ok_or(bad.clone())?;
        let id = whole(value("id").as_ref(), u32::MAX / 2).filter(|&id| id > 0).ok_or(Error::Damaged("a point's id"))?;
        (n as usize, id)
    };
    let at = read_place(value("at").as_ref()).ok_or(Error::Damaged("a place"))?;
    let orders = read_orders(raw_of("orders").ok_or(bad)?)?;
    Ok(Entry { team, n, id, at, orders })
}

struct Read1 {
    pln: String,
    next: PointId,
    points: Vec<Entry>,
    lost: Vec<Lost>,
}

fn read_file(text: &str) -> Result<Read1, Error> {
    if json::parse(text).is_none() {
        return Err(Error::Damaged("not JSON"));
    }
    let not_ours = Error::Damaged("not an orders file");
    let top = json::fields(text).ok_or(not_ours.clone())?;
    let raw_of = |key: &str| top.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
    let value = |key: &str| raw_of(key).and_then(json::parse);
    match value("format").and_then(|v| v.num()) {
        Some(f) if f == f64::from(FORMAT) => {}
        Some(f) if f > f64::from(FORMAT) => return Err(Error::Newer),
        _ => return Err(not_ours),
    }
    let list = |key: &str, most: usize| -> Result<Vec<&str>, Error> {
        let Some(raw) = raw_of(key) else { return Ok(Vec::new()) };
        let items = json::items(raw).ok_or(not_ours.clone())?;
        if items.len() > most {
            return Err(Error::Damaged("too many points"));
        }
        Ok(items)
    };
    let points = list("points", MOST_POINTS)?.into_iter().map(|raw| read_entry(raw, false)).collect::<Result<Vec<_>, _>>()?;
    let mut ids = std::collections::HashSet::new();
    if !points.iter().all(|p| ids.insert(p.id)) {
        return Err(Error::Damaged("a point's id"));
    }
    let mut lost = Vec::new();
    for raw in list("lost", MOST_POINTS * MOST_ORDERS)? {
        let e = read_entry(raw, true)?;
        lost.extend(e.orders.into_iter().map(|order| Lost { team: e.team, at: e.at, order }));
    }
    let next = whole(value("next").as_ref(), u32::MAX / 2).unwrap_or(1);
    let pln = value("pln").and_then(|v| v.str().map(str::to_string)).ok_or(not_ours)?;
    Ok(Read1 { pln, next, points, lost })
}

/// What the plan file says of a point, as written
fn said(p: &PlanPoint) -> (Action, [String; 3], i32) {
    let p = p.plain();
    (p.action, written(p.aim), p.code)
}

/// Lay one team's file entries over its chain: each on a point at its place, the same one of the
/// chain first. When the plan file changed, a point that says something else keeps what the plan
/// file says, and of the orders only those it has no words for.
fn lay(team: u32, points: &mut [PlanPoint], entries: Vec<Entry>, changed: bool, lost: &mut Vec<Lost>) {
    let waypoints = crate::plan::edit::waypoints(points);
    let mut taken = vec![false; waypoints.len()];
    // The places of the route's points as the plan file had them and as it has them now
    let had: Vec<[String; 3]> = entries.iter().map(|e| written(e.at)).collect();
    let has: Vec<[String; 3]> = waypoints.iter().map(|&i| written(points[i].at)).collect();
    // Points on one spot cannot be told apart once the route changed, unless their orders are alike
    let unsure: Vec<bool> = entries.iter().map(|e| {
        let at = written(e.at);
        let shared = had.iter().filter(|p| **p == at).count().max(has.iter().filter(|p| **p == at).count()) > 1;
        let alike = had.iter().filter(|p| **p == at).count() == has.iter().filter(|p| **p == at).count() && entries.iter().filter(|o| written(o.at) == at).all(|o| o.orders == e.orders);
        changed && had != has && shared && !alike
    }).collect();
    for (e, unsure) in entries.into_iter().zip(unsure) {
        let at = written(e.at);
        if unsure {
            // What a point there still says for itself is not lost
            let said_there = |o: &Kept| waypoints.iter().any(|&i| written(points[i].at) == at && points[i].orders.contains(o));
            lost.extend(e.orders.into_iter().filter(|o| !said_there(o)).map(|order| Lost { team, at: e.at, order }));
            continue;
        }
        let free = |k: &usize| !taken[*k] && written(points[waypoints[*k]].at) == at;
        let Some(k) = Some(e.n).filter(|k| *k < waypoints.len() && free(k)).or_else(|| (0..waypoints.len()).find(free)) else {
            lost.extend(e.orders.into_iter().map(|order| Lost { team, at: e.at, order }));
            continue;
        };
        taken[k] = true;
        let point = &mut points[waypoints[k]];
        let filed = PlanPoint { orders: e.orders, ..point.clone() };
        point.id = e.id;
        if !changed || said(&filed) == said(point) {
            point.orders = filed.orders;
            continue;
        }
        for order in filed.orders {
            match &order {
                Kept::Known(o) if o.words().is_some() => {
                    if !point.orders.contains(&order) {
                        lost.push(Lost { team, at: e.at, order });
                    }
                }
                _ if point.orders.len() < MOST_ORDERS => point.orders.push(order),
                _ => lost.push(Lost { team, at: e.at, order }),
            }
        }
    }
}

/// Lay the orders file's text over the plan as its `.pln` read
pub fn apply(doc: &mut PlanDoc, text: &str, pln: &[u8]) -> Result<(), Error> {
    if text.len() as u64 > MOST_BYTES {
        return Err(Error::TooLarge);
    }
    let file = read_file(text)?;
    let changed = file.pln != check_sum(pln);
    let top = file.points.iter().map(|p| p.id).max().unwrap_or(0);
    let mut entries = file.points;
    let mut lost = Vec::new();
    // The points take the file's ids; those it does not name are numbered after them
    for p in doc.routes.iter_mut().flat_map(|r| &mut r.points) {
        p.id = 0;
    }
    for route in &mut doc.routes {
        let (mine, rest): (Vec<Entry>, Vec<Entry>) = entries.into_iter().partition(|e| e.team == route.team);
        entries = rest;
        lay(route.team, &mut route.points, mine, changed, &mut lost);
    }
    // Entries of a team the plan no longer has
    for e in entries {
        lost.extend(e.orders.into_iter().map(|order| Lost { team: e.team, at: e.at, order }));
    }
    lost.extend(file.lost);
    doc.lost = lost;
    doc.next = file.next.max(top + 1);
    doc.number();
    Ok(())
}

/// Orders file bytes as text
fn decode(bytes: Vec<u8>) -> Result<String, Error> {
    if bytes.len() as u64 > MOST_BYTES {
        return Err(Error::TooLarge);
    }
    String::from_utf8(bytes).map_err(|_| Error::Damaged("not JSON"))
}

/// The orders text that goes with the plan file of `pln`, none when there is none
fn text_of(pln: &Path, bytes: Option<&[u8]>) -> Result<Option<String>, Error> {
    current(pln, bytes)?.map(decode).transpose()
}

/// Where the orders the plan file on disk belongs with are held while the pair changes
fn before_of(pln: &Path) -> PathBuf {
    pln.with_extension("before.orders")
}

/// The orders file's bytes for the plan file of `pln` that reads as `bytes`: those held from
/// before when a write stopped before the new plan file was in place
fn current(pln: &Path, bytes: Option<&[u8]>) -> Result<Option<Vec<u8>>, Error> {
    let unreadable = Error::Damaged("not readable");
    let read = |file: &Path| -> Result<Option<Vec<u8>>, Error> {
        let f = match std::fs::File::open(file) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(unreadable.clone()),
        };
        let mut out = Vec::new();
        // The line naming the two plan files stands before a held file
        f.take(MOST_BYTES + 100).read_to_end(&mut out).map_err(|_| unreadable.clone())?;
        Ok(Some(out))
    };
    if let Some((held, bytes)) = read(&before_of(pln)).ok().flatten().zip(bytes) {
        if let Some(end) = held.iter().position(|&b| b == b'\n') {
            let (head, rest) = held.split_at(end + 1);
            let sum = check_sum(bytes);
            let mut names = std::str::from_utf8(head).unwrap_or("").split_whitespace();
            if let (Some(old), Some(new)) = (names.next(), names.next()) {
                if old == sum && new != sum {
                    return Ok((!rest.is_empty()).then(|| rest.to_vec()));
                }
            }
        }
    }
    read(&path_of(pln))
}

/// Whether `pln` has orders beside it
pub fn has_orders(pln: &Path) -> bool {
    !matches!(current(pln, crate::gamedata::read(pln).ok().as_deref()), Ok(None))
}

/// The plan file and its orders file (none: the plan needs none), so that a write that stops at any
/// point leaves the old pair or the new one to be read. An orders file there that `keep` picks is
/// kept beside, once the old pair's is held
fn publish(pln: &Path, bytes: &[u8], orders: Option<&[u8]>, keep: impl Fn(&[u8]) -> bool) -> anyhow::Result<()> {
    let file = path_of(pln);
    let before = before_of(pln);
    let was = match std::fs::read(pln) {
        Ok(was) => Some(was),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    match &was {
        Some(was) => {
            let old = current(pln, Some(was)).unwrap_or(None).unwrap_or_default();
            let mut held = format!("{} {}\n", check_sum(was), check_sum(bytes)).into_bytes();
            held.extend(old);
            write_atomic(&before, &held)?;
        }
        None => remove(&before)?,
    }
    match std::fs::read(&file) {
        Ok(there) if keep(&there) && Some(there.as_slice()) != orders => {
            crate::launcher::keep_file::set_aside(&file)?;
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // Not read, so not written over either
        Err(_) => {
            crate::launcher::keep_file::set_aside(&file)?;
        }
    }
    match orders {
        Some(orders) => write_atomic(&file, orders)?,
        None => remove(&file)?,
    }
    write_atomic(pln, bytes)?;
    // Left behind it is not read again: it names the plan file that was
    let _ = std::fs::remove_file(&before);
    Ok(())
}

/// The plan of `pln` with the orders of the file beside it
pub fn load(pln: &Path) -> anyhow::Result<Loaded> {
    let mut doc = PlanDoc::from_plan(crate::plan::read(pln)?);
    let bytes = crate::gamedata::read(pln)?;
    let problem = match text_of(pln, Some(&bytes)) {
        Ok(Some(text)) => apply(&mut doc, &text, &bytes).err(),
        Ok(None) => None,
        Err(e) => Some(e),
    };
    Ok(Loaded { doc, problem })
}

/// Write the plan file, and its orders file when the plan needs one: the pair on disk stays
/// readable if the write stops. A plan the reader would refuse is not written
pub fn save(doc: &PlanDoc, pln: &Path) -> anyhow::Result<()> {
    let bytes = write::bytes(&doc.plain_plan());
    let orders = doc.needs_orders_file().then(|| text(doc, &bytes));
    if let Some(orders) = &orders {
        anyhow::ensure!(orders.len() as u64 <= MOST_BYTES, "the plan's orders are too large to keep");
        if let Err(Error::Damaged(what)) = read_file(orders) {
            anyhow::bail!("the plan's orders cannot be kept: {what}");
        }
    }
    // One that does not read is never written over or removed
    let unread = |there: &[u8]| !decode(there.to_vec()).is_ok_and(|text| read_file(&text).is_ok());
    publish(pln, &bytes, orders.as_deref().map(str::as_bytes), unread)
}

/// Takes a file away; one that is not there is as good
fn remove(file: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Gives `to` the orders file `from` has, byte for byte; none there when `from` has none
pub fn carry(from: &Path, to: &Path) -> std::io::Result<()> {
    let held = current(from, crate::gamedata::read(from).ok().as_deref()).map_err(|_| std::io::Error::other("the orders file does not read"))?;
    remove(&before_of(to))?;
    match held {
        Some(bytes) => write_atomic(&path_of(to), &bytes),
        None => remove(&path_of(to)),
    }
}

/// Takes away what stands beside the plan file `pln`
pub fn remove_beside(pln: &Path) {
    let _ = std::fs::remove_file(path_of(pln));
    let _ = std::fs::remove_file(before_of(pln));
}

/// The orders file of the plan the planning pages hold: they show the plan file's lines
/// alone, and the file goes wherever the plan is written
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Carried {
    #[default]
    None,
    /// The orders, and the plan file's bytes they belong to
    Doc { doc: PlanDoc, pln: Vec<u8> },
    /// An orders file this version cannot read, kept as it is
    Unread(Vec<u8>),
}

impl Carried {
    /// What is beside the plan file at `pln`
    pub fn load(pln: &Path) -> Carried {
        let bytes = crate::gamedata::read(pln).ok();
        let read = match text_of(pln, bytes.as_deref()) {
            Ok(None) => return Carried::None,
            Ok(Some(text)) => crate::plan::read(pln).ok().zip(crate::gamedata::read(pln).ok()).and_then(|(plan, bytes)| {
                let mut doc = PlanDoc::from_plan(plan);
                apply(&mut doc, &text, &bytes).ok()?;
                Some(Carried::Doc { doc, pln: bytes })
            }),
            Err(_) => None,
        };
        read.or_else(|| current(pln, bytes.as_deref()).ok().flatten().map(Carried::Unread)).unwrap_or_default()
    }

    /// The orders laid over `plan` as the pages hold it now
    fn now(&self, plan: &Plan) -> Option<PlanDoc> {
        let Carried::Doc { doc, pln } = self else { return None };
        let bytes = write::bytes(plan);
        let mut now = PlanDoc::from_plan(plan.clone());
        apply(&mut now, &text(doc, pln), &bytes).ok()?;
        // A plain order the plan no longer says was taken away on these pages: it is not lost
        now.lost.retain(|l| doc.lost.contains(l) || !matches!(&l.order, Kept::Known(o) if o.is_original()));
        Some(now)
    }

    /// The orders not shown, in the whole of `plan`
    pub fn hidden(&self, plan: &Plan) -> usize {
        self.now(plan).map_or(0, |d| d.routes.iter().flat_map(|r| &r.points).map(PlanPoint::hidden_orders).sum())
    }

    /// The orders not shown on a team's points, or on its `k`th placed point
    pub fn hidden_at(&self, plan: &Plan, team: u32, k: Option<usize>) -> usize {
        let Some(doc) = self.now(plan) else { return 0 };
        let points = doc.route(team).unwrap_or_default().iter().filter(|p| !p.route);
        points.enumerate().filter(|(n, _)| k.is_none_or(|k| k == *n)).map(|(_, p)| p.hidden_orders()).sum()
    }

    /// The same without the orders of a team, or of its `k`th placed point, which are being deleted
    pub fn without(&self, plan: &Plan, team: u32, k: Option<usize>) -> Carried {
        let Some(mut doc) = self.now(plan) else { return self.clone() };
        for route in doc.routes.iter_mut().filter(|r| r.team == team) {
            for (n, point) in route.points.iter_mut().filter(|p| !p.route).enumerate() {
                if k.is_none_or(|k| k == n) {
                    point.orders.clear();
                }
            }
        }
        Carried::Doc { doc, pln: write::bytes(plan) }
    }

    /// Writes `plan` at `to` with what is carried. An orders file at `to` that is another plan's
    /// is moved aside; beside a `copy` the program writes over and over, it is taken away
    pub fn save(&self, plan: &Plan, to: &Path, copy: bool) -> anyhow::Result<()> {
        let bytes = write::bytes(plan);
        match self {
            Carried::Doc { .. } => {
                if let Some(doc) = self.now(plan) {
                    return save(&doc, to);
                }
            }
            Carried::None => {}
            Carried::Unread(orders) => return publish(to, &bytes, Some(orders), |_| !copy),
        }
        publish(to, &bytes, None, |_| !copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::orders::tests::{order, plan, ALL};

    /// A plan with every kind of new thing: a throw at a spot, a timed post, orders of one place,
    /// triggers of each kind, an unknown order and a lost one
    fn new_orders() -> PlanDoc {
        let mut doc = PlanDoc::from_plan(plan(&[(1, ALL), (2, "MoveTo 1 1 1 0\nMoveTo 2 2 2 0")]));
        let known = |what, target, start, end| Kept::Known(order(what, target, start, end));
        doc.edit(2, |p| {
            p[0].orders = vec![
                known(What::Flashbang, Target::Spot([5.5, 0.25, -3.0]), Trigger::Seconds(3), None),
                known(What::ClearRoom, Target::None, Trigger::Now, None),
                Kept::Known(crate::plan::orders::Order { who: Who::Place(2), ..order(What::Defend, Target::None, Trigger::Never, Some(Trigger::Clear { seconds: 5 })) }),
                Kept::Unknown { raw: "{\"kind\": \"dance\", \"steps\": [1, 2.50], \"name\": \"a \\\"b\\\"\", \"must\": true}".into(), must: true },
            ];
            p[1].orders = vec![
                known(What::Wait, Target::None, Trigger::After { team: 1, point: 2, order: Some(0), delay: 4 }, None),
                known(What::Cover, Target::Door([1.0, 2.0, 3.0]), Trigger::Meet(9), Some(Trigger::After { team: 1, point: 1, order: None, delay: 0 })),
                known(What::Object, Target::Object("bomb 1\\2".into()), Trigger::GoCode(3), None),
            ];
        });
        doc.lost.push(crate::plan::orders::Lost { team: 2, at: [7.0, 0.0, 7.0], order: known(What::Search, Target::None, Trigger::Now, None) });
        doc
    }

    fn reread(doc: &PlanDoc, pln: &[u8]) -> PlanDoc {
        let mut back = PlanDoc::from_plan(crate::plan::parse(&pln.iter().map(|&b| b as char).collect::<String>()).unwrap());
        apply(&mut back, &text(doc, pln), pln).unwrap();
        back
    }

    fn bytes(doc: &PlanDoc) -> Vec<u8> {
        write::bytes(&doc.plain_plan())
    }

    #[test]
    fn the_orders_and_ids_come_back_as_written_and_unknown_ones_unchanged() {
        let doc = new_orders();
        let pln = bytes(&doc);
        let back = reread(&doc, &pln);
        assert_eq!(back.routes, doc.routes);
        assert_eq!(back.lost, doc.lost);
        assert_eq!(back.next, doc.next);
        assert_eq!(text(&back, &pln), text(&doc, &pln));
        assert!(text(&back, &pln).contains("{\"kind\": \"dance\", \"steps\": [1, 2.50], \"name\": \"a \\\"b\\\"\", \"must\": true}"));
        assert!(text(&doc, &pln).starts_with("{\"format\":1,"));
    }

    #[test]
    fn a_kind_trigger_or_field_of_a_newer_version_is_kept() {
        let doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0")]));
        let pln = bytes(&doc);
        for o in [
            "{\"kind\":\"dance\"}",
            "{\"kind\":\"search\",\"start\":{\"on\":\"moon\"},\"must\":false}",
            "{\"kind\":\"search\",\"start\":{\"on\":\"now\"},\"loudly\":true,\"must\":false}",
            "{\"kind\":\"search\",\"start\":{\"on\":\"time\",\"seconds\":3,\"of\":1},\"must\":false}",
        ] {
            let file = format!("{{\"format\":1,\"pln\":\"0\",\"next\":2,\"points\":[{{\"team\":1,\"n\":0,\"id\":1,\"at\":[1,0,0],\"orders\":[{o}]}}]}}");
            let mut back = doc.clone();
            apply(&mut back, &file, &pln).unwrap();
            assert_eq!(back.route(1).unwrap()[0].orders, [Kept::Unknown { raw: o.into(), must: false }], "{o}");
            assert!(text(&back, &pln).contains(o));
        }
    }

    #[test]
    fn a_plan_changed_elsewhere_keeps_the_orders_whose_point_is_still_there() {
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nMoveTo 3 0 0 0\nBreachDoor 4 0 0 0")]));
        let search = Kept::Known(order(What::Search, Target::None, Trigger::Now, None));
        let timed = Kept::Known(order(What::Breach, Target::None, Trigger::Seconds(9), None));
        doc.edit(1, |p| {
            p[1].orders = vec![search.clone()];
            p[2].orders = vec![search.clone()];
            p[3].orders = vec![timed.clone(), search.clone()];
        });
        let pln = bytes(&doc);
        // The second point is deleted and the breach made a plain point by another program
        let changed = String::from_utf8(pln.clone()).unwrap().replace("MoveTo 2 0 0 0\n", "").replace("BreachDoor 4 0 0 -1", "MoveTo 4 0 0 0");
        let mut back = PlanDoc::from_plan(crate::plan::parse(&changed).unwrap());
        apply(&mut back, &text(&doc, &pln), changed.as_bytes()).unwrap();
        let r = back.route(1).unwrap();
        assert_eq!(r.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 3, 4]);
        assert_eq!(r[1].orders, std::slice::from_ref(&search));
        assert_eq!(r[2].orders, std::slice::from_ref(&search), "the breach the game removed is not put back");
        let lost: Vec<(f32, &Kept)> = back.lost.iter().map(|l| (l.at[0], &l.order)).collect();
        assert_eq!(lost, [(2.0, &search), (4.0, &timed)]);
    }

    #[test]
    fn damaged_and_hostile_files_are_refused_and_the_plan_stays() {
        let doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0")]));
        let pln = bytes(&doc);
        let file = |points: &str| format!("{{\"format\":1,\"pln\":\"0\",\"next\":2,\"points\":[{points}]}}");
        let point = |orders: &str| file(&format!("{{\"team\":1,\"n\":0,\"id\":1,\"at\":[1,0,0],\"orders\":[{orders}]}}"));
        let o = |fields: &str| point(&format!("{{{fields}}}"));
        let many = |n: usize, one: &str| vec![one; n].join(",");
        let p = |id: usize| format!("{{\"team\":1,\"n\":0,\"id\":{id},\"at\":[1,0,0],\"orders\":[]}}");
        let cases = [
            ("", Error::Damaged("not JSON")),
            ("{\"format\":1", Error::Damaged("not JSON")),
            ("[1]", Error::Damaged("not an orders file")),
            (&"[".repeat(100_000), Error::Damaged("not JSON")),
            ("{\"format\":2,\"points\":[]}", Error::Newer),
            (&file("7"), Error::Damaged("a point")),
            (&file("{\"team\":1,\"n\":0,\"id\":0,\"at\":[1,0,0],\"orders\":[]}"), Error::Damaged("a point's id")),
            (&file(&format!("{},{}", p(1), p(1))), Error::Damaged("a point's id")),
            (&file("{\"team\":1,\"n\":0,\"id\":1,\"at\":[1,1e999,0],\"orders\":[]}"), Error::Damaged("a place")),
            (&file("{\"team\":99,\"n\":0,\"id\":1,\"at\":[1,0,0],\"orders\":[]}"), Error::Damaged("a point")),
            (&file(&(1..=3000).map(p).collect::<Vec<_>>().join(",")), Error::Damaged("too many points")),
            (&point(&many(7, "{\"kind\":\"search\"}")), Error::Damaged("too many orders at a point")),
            (&point("5"), Error::Damaged("an order")),
            (&o("\"kind\":\"wait\",\"start\":{\"on\":\"code\",\"code\":4},\"must\":false"), Error::Damaged("a trigger")),
            (&o("\"kind\":\"wait\",\"start\":{\"on\":\"meet\",\"point\":0},\"must\":false"), Error::Damaged("a trigger")),
            (&o("\"kind\":\"wait\",\"start\":{\"on\":\"time\",\"seconds\":-1},\"must\":false"), Error::Damaged("a trigger")),
            (&o("\"kind\":\"wait\",\"start\":{\"on\":\"time\",\"seconds\":1.5},\"must\":false"), Error::Damaged("a trigger")),
            (&o("\"kind\":\"frag\",\"start\":{\"on\":\"now\"},\"target\":{\"spot\":[1,2]},\"must\":false"), Error::Damaged("a target")),
            (&o("\"kind\":\"object\",\"start\":{\"on\":\"now\"},\"target\":{\"object\":\"a\\nb\"},\"must\":false"), Error::Damaged("a target")),
            (&o("\"kind\":\"object\",\"start\":{\"on\":\"now\"},\"target\":{\"object\":\"a\\\"b\"},\"must\":false"), Error::Damaged("a target")),
            (&o(&format!("\"kind\":\"object\",\"start\":{{\"on\":\"now\"}},\"target\":{{\"object\":\"{}\"}},\"must\":false", "x".repeat(200))), Error::Damaged("a target")),
            (&o("\"kind\":\"search\",\"start\":{\"on\":\"now\"},\"who\":6,\"must\":false"), Error::Damaged("an order")),
        ];
        for (text, want) in cases {
            let mut back = doc.clone();
            assert_eq!(apply(&mut back, text, &pln), Err(want), "{}", &text[..text.len().min(200)]);
            assert_eq!(back, doc, "a refused file changes nothing");
        }
    }

    #[test]
    fn saving_writes_both_files_and_drops_the_orders_file_no_longer_needed() {
        let dir = tempfile::tempdir().unwrap();
        let pln = dir.path().join("night.pln");
        let file = dir.path().join("night.orders.json");
        assert_eq!(path_of(&pln), file);
        let mut doc = new_orders();
        save(&doc, &pln).unwrap();
        assert_eq!(std::fs::read(&pln).unwrap(), bytes(&doc));
        let back = load(&pln).unwrap();
        assert_eq!((back.problem, back.doc.routes), (None, doc.routes.clone()));
        doc.edit(2, |p| p.iter_mut().for_each(|p| p.orders.clear()));
        doc.lost.clear();
        save(&doc, &pln).unwrap();
        assert!(!file.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no part files left");
    }

    #[test]
    fn an_orders_file_that_does_not_read_is_set_aside_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let pln = dir.path().join("night.pln");
        save(&new_orders(), &pln).unwrap();
        for (text, want) in [("{\"format\":9}".to_string(), Error::Newer), (" ".repeat(MOST_BYTES as usize + 1), Error::TooLarge)] {
            std::fs::write(path_of(&pln), &text).unwrap();
            let got = load(&pln).unwrap();
            assert_eq!(got.problem, Some(want));
            save(&got.doc, &pln).unwrap();
            assert!(!path_of(&pln).exists());
            let aside: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".old")).collect();
            assert!(aside.iter().any(|e| std::fs::read_to_string(e.path()).unwrap() == text));
        }
    }

    #[test]
    fn every_installed_plan_saves_with_no_orders_file_and_keeps_new_orders() {
        let files = crate::plan::orders::tests::installed();
        if files.is_empty() {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and data/ holds no plan");
            println!("SKIPPED: no plans under data");
            return;
        }
        let mut n = 0;
        for path in &files {
            let Ok(plan) = crate::plan::read(path) else { continue };
            let mut doc = PlanDoc::from_plan(plan);
            let Some(k) = doc.routes.iter().position(|r| !r.points.is_empty()) else { continue };
            let team = doc.routes[k].team;
            doc.edit(team, |p| p[0].orders.insert(0, Kept::Known(order(What::Search, Target::None, Trigger::Now, None))));
            let pln = bytes(&doc);
            let back = reread(&doc, &pln);
            assert_eq!(back.lost, [], "{}", path.display());
            assert_eq!(back.route(team).unwrap()[0].orders, doc.route(team).unwrap()[0].orders, "{}", path.display());
            n += 1;
        }
        println!("plan files: {n} keep a new order through a save and a read");
    }

    /// A plan file with orders beside it: a search at its second point
    fn with_orders(dir: &Path) -> std::path::PathBuf {
        let pln = dir.join("a.pln");
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 2 0 0 0\nMoveTo 3 0 0 0"), (2, "MoveTo 9 0 0 0")]));
        doc.edit(1, |p| p[1].orders.push(Kept::Known(order(What::Search, Target::None, Trigger::Now, None))));
        save(&doc, &pln).unwrap();
        pln
    }

    fn read_plan(pln: &Path) -> Plan {
        crate::plan::read(pln).unwrap()
    }

    #[test]
    fn a_points_hidden_orders_are_those_a_plan_line_does_not_show() {
        let mut doc = PlanDoc::from_plan(plan(&[(1, "BreachDoor 1 0 0 -1\nMoveTo 2 0 0 0")]));
        assert_eq!(doc.route(1).unwrap().iter().map(PlanPoint::hidden_orders).collect::<Vec<_>>(), [0, 0]);
        let search = Kept::Known(order(What::Search, Target::None, Trigger::Now, None));
        doc.edit(1, |p| {
            p[0].orders.push(search.clone());
            p[1].orders = vec![search.clone(), Kept::Unknown { raw: "{}".into(), must: false }];
        });
        assert_eq!(doc.route(1).unwrap().iter().map(PlanPoint::hidden_orders).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_plan_without_orders_carries_nothing_and_is_written_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        let pln = dir.path().join("a.pln");
        write::save(&plan(&[(1, "MoveTo  1 0 0 0")]), &pln).unwrap();
        let carried = Carried::load(&pln);
        assert_eq!(carried, Carried::None);
        let held = read_plan(&pln);
        assert_eq!(carried.hidden(&held), 0);
        let to = dir.path().join("b.pln");
        carried.save(&held, &to, false).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), write::bytes(&held));
        assert!(!path_of(&to).exists());
    }

    #[test]
    fn the_orders_go_with_the_plan_under_any_name_and_stay_with_their_points() {
        let dir = tempfile::tempdir().unwrap();
        let pln = with_orders(dir.path());
        let carried = Carried::load(&pln);
        let mut held = read_plan(&pln);
        assert_eq!((carried.hidden(&held), carried.hidden_at(&held, 1, None), carried.hidden_at(&held, 1, Some(1)), carried.hidden_at(&held, 1, Some(0))), (1, 1, 1, 0));
        // A point added before it by the game's page
        let t = &mut held.teams[0];
        let mut pts = crate::plan::edit::chain(t);
        pts.insert(1, write::Point::go([5.0, 0.0, 0.0], crate::plan::RoeMode::Engage, crate::plan::RoeSpeed::Normal));
        crate::plan::edit::store(t, &pts);
        let to = dir.path().join("b.pln");
        carried.save(&held, &to, false).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), write::bytes(&held));
        let back = load(&to).unwrap();
        assert_eq!(back.problem, None);
        assert_eq!(back.doc.route(1).unwrap().iter().map(|p| p.orders.len()).collect::<Vec<_>>(), [0, 0, 1, 0]);
        assert!(back.doc.lost.is_empty());
    }

    #[test]
    fn orders_deleted_with_their_point_are_not_listed_as_lost() {
        let dir = tempfile::tempdir().unwrap();
        let pln = with_orders(dir.path());
        let mut held = read_plan(&pln);
        let carried = Carried::load(&pln).without(&held, 1, Some(1));
        let t = &mut held.teams[0];
        let mut pts = crate::plan::edit::chain(t);
        pts.remove(1);
        crate::plan::edit::store(t, &pts);
        carried.save(&held, &pln, false).unwrap();
        assert!(!path_of(&pln).exists(), "nothing left that needs the file");
        // All of a team
        let pln = with_orders(dir.path());
        let held = read_plan(&pln);
        let carried = Carried::load(&pln).without(&held, 1, None);
        assert_eq!(carried.hidden(&held), 0);
    }

    #[test]
    fn a_plain_order_the_games_page_takes_away_is_not_listed_as_lost() {
        let dir = tempfile::tempdir().unwrap();
        let pln = dir.path().join("a.pln");
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nBreachDoor 2 0 0 -1")]));
        doc.edit(1, |p| p[0].orders.push(Kept::Known(order(What::Search, Target::None, Trigger::Now, None))));
        save(&doc, &pln).unwrap();
        let mut held = read_plan(&pln);
        let t = &mut held.teams[0];
        let mut pts = crate::plan::edit::chain(t);
        pts[1].action = Action::Go;
        crate::plan::edit::store(t, &pts);
        Carried::load(&pln).save(&held, &pln, false).unwrap();
        let back = load(&pln).unwrap().doc;
        assert_eq!(back.lost, []);
        assert_eq!(back.route(1).unwrap().iter().map(|p| p.orders.len()).collect::<Vec<_>>(), [1, 0]);
    }

    #[test]
    fn another_plans_orders_file_is_moved_aside_and_an_unread_one_travels_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let pln = with_orders(dir.path());
        let theirs = std::fs::read(path_of(&pln)).unwrap();
        let other = plan(&[(1, "MoveTo 1 0 0 0")]);
        Carried::None.save(&other, &pln, false).unwrap();
        assert!(!path_of(&pln).exists());
        assert_eq!(std::fs::read(dir.path().join("a.orders.json.old")).unwrap(), theirs);
        let pln = with_orders(dir.path());
        Carried::None.save(&other, &pln, true).unwrap();
        assert!(!path_of(&pln).exists() && !dir.path().join("a.orders.json.old2").exists());
        std::fs::write(path_of(&pln), "{\"format\":9}").unwrap();
        let carried = Carried::load(&pln);
        assert_eq!(carried, Carried::Unread(b"{\"format\":9}".to_vec()));
        let to = dir.path().join("c.pln");
        carried.save(&other, &to, false).unwrap();
        assert_eq!(std::fs::read(path_of(&to)).unwrap(), b"{\"format\":9}");
        carried.save(&other, &to, false).unwrap();
        assert!(!dir.path().join("c.orders.json.old").exists(), "the same file is not set aside");
    }

    #[test]
    fn an_orders_file_is_copied_with_its_plan_or_taken_from_where_there_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let pln = with_orders(dir.path());
        let to = dir.path().join("copy.pln");
        carry(&pln, &to).unwrap();
        assert_eq!(std::fs::read(path_of(&to)).unwrap(), std::fs::read(path_of(&pln)).unwrap());
        carry(&dir.path().join("none.pln"), &to).unwrap();
        assert!(!path_of(&to).exists());
    }

    /// The draft's old pair on disk, and a new plan of another point and order to save over it
    fn old_and_new(dir: &Path) -> (PathBuf, PlanDoc, PlanDoc) {
        let pln = dir.join("a.pln");
        let search = Kept::Known(order(What::Search, Target::None, Trigger::Now, None));
        let mut old = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 1 100 0 0")]));
        old.edit(1, |p| p[1].orders.push(search));
        save(&old, &pln).unwrap();
        let old = load(&pln).unwrap().doc;
        let mut new = old.clone();
        new.edit(1, |p| {
            p[0].orders = vec![Kept::Known(order(What::ClearRoom, Target::None, Trigger::Now, None))];
            p[1].at[0] = 200.0;
        });
        (pln, old, new)
    }

    /// A folder where a file's temporary copy goes: that write fails
    fn block(file: &Path) -> PathBuf {
        let tmp = file.with_extension("rr-new");
        std::fs::create_dir(&tmp).unwrap();
        tmp
    }

    fn reads_as(pln: &Path, doc: &PlanDoc) {
        let back = load(pln).unwrap();
        assert_eq!(back.problem, None);
        assert_eq!((&back.doc.routes, &back.doc.lost), (&doc.routes, &doc.lost));
    }

    #[test]
    fn a_save_that_fails_at_either_write_leaves_the_old_pair() {
        let dir = tempfile::tempdir().unwrap();
        let (pln, old, new) = old_and_new(dir.path());
        for blocked in [path_of(&pln), pln.clone()] {
            let tmp = block(&blocked);
            assert!(save(&new, &pln).is_err(), "{}", blocked.display());
            reads_as(&pln, &old);
            // Tried again while it still fails, the old pair is still there
            assert!(save(&new, &pln).is_err());
            reads_as(&pln, &old);
            // A copy of it is the old pair too
            std::fs::remove_dir(&tmp).unwrap();
            let copy = dir.path().join("copy.pln");
            std::fs::copy(&pln, &copy).unwrap();
            carry(&pln, &copy).unwrap();
            reads_as(&copy, &old);
        }
        save(&new, &pln).unwrap();
        reads_as(&pln, &new);
    }

    #[test]
    fn a_failed_save_of_a_plan_that_needs_no_orders_file_leaves_the_old_pair() {
        let dir = tempfile::tempdir().unwrap();
        let (pln, old, mut new) = old_and_new(dir.path());
        new.edit(1, |p| p.iter_mut().for_each(|q| q.orders.clear()));
        assert!(!new.needs_orders_file());
        let tmp = block(&pln);
        assert!(save(&new, &pln).is_err());
        reads_as(&pln, &old);
        std::fs::remove_dir(tmp).unwrap();
        save(&new, &pln).unwrap();
        assert!(!path_of(&pln).exists());
        assert_eq!(load(&pln).unwrap().doc.route(1).unwrap().iter().map(|p| p.orders.len()).sum::<usize>(), 0);
    }

    #[test]
    fn a_plan_the_reader_would_refuse_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let (pln, old, _) = old_and_new(dir.path());
        let search = Kept::Known(order(What::Search, Target::None, Trigger::Now, None));
        let mut many = old.clone();
        many.edit(1, |p| p[0].orders = vec![search.clone(); MOST_ORDERS + 1]);
        let mut long = old.clone();
        long.edit(1, |p| p[0].orders = vec![Kept::Known(order(What::Object, Target::Object("n".repeat(MOST_NAME + 1)), Trigger::Now, None))]);
        for doc in [many, long] {
            assert!(save(&doc, &pln).is_err());
            reads_as(&pln, &old);
        }
    }

    #[test]
    fn a_changed_plan_never_puts_more_orders_on_a_point_than_the_reader_takes() {
        let dir = tempfile::tempdir().unwrap();
        let pln = dir.path().join("a.pln");
        let search = Kept::Known(order(What::Search, Target::None, Trigger::Now, None));
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0")]));
        doc.edit(1, |p| p[0].orders = vec![search.clone(); MOST_ORDERS]);
        save(&doc, &pln).unwrap();
        // Another program gives the point an action of its own
        write::save(&plan(&[(1, "BreachDoor 1 0 0 -1")]), &pln).unwrap();
        let back = load(&pln).unwrap().doc;
        assert_eq!(back.route(1).unwrap()[0].orders.len(), MOST_ORDERS);
        assert_eq!(back.lost.len(), 1);
        save(&back, &pln).unwrap();
        assert_eq!(load(&pln).unwrap().problem, None);
    }

    #[test]
    fn orders_of_two_points_on_one_spot_are_lost_rather_than_given_to_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let pln = dir.path().join("a.pln");
        let search = Kept::Known(order(What::Search, Target::None, Trigger::Now, None));
        let mut doc = PlanDoc::from_plan(plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 1 100 0 0\nMoveTo 1 100 0 0")]));
        doc.edit(1, |p| p[1].orders.push(search.clone()));
        save(&doc, &pln).unwrap();
        // The first of the two is deleted by a program that writes the plan file alone
        write::save(&plan(&[(1, "MoveTo 1 0 0 0\nMoveTo 1 100 0 0")]), &pln).unwrap();
        let back = load(&pln).unwrap().doc;
        assert_eq!(back.route(1).unwrap().iter().map(|p| p.orders.len()).sum::<usize>(), 0);
        assert_eq!(back.lost.iter().map(|l| l.order.clone()).collect::<Vec<_>>(), [search]);
    }

    #[test]
    fn two_points_on_one_spot_keep_their_orders_while_the_route_is_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let pln = dir.path().join("a.pln");
        let search = Kept::Known(order(What::Search, Target::None, Trigger::Now, None));
        let mut doc = PlanDoc::from_plan(plan(&[(0, "MoveTo 1 0 0 0"), (1, "MoveTo 1 100 0 0\nMoveTo 1 100 0 0")]));
        doc.edit(1, |p| p[1].orders.push(search));
        save(&doc, &pln).unwrap();
        let doc = load(&pln).unwrap().doc;
        // Another team's route changes the plan file
        write::save(&plan(&[(0, "MoveTo 2 0 0 0"), (1, "MoveTo 1 100 0 0\nMoveTo 1 100 0 0")]), &pln).unwrap();
        let back = load(&pln).unwrap().doc;
        assert_eq!(back.route(1), doc.route(1));
        assert!(back.lost.is_empty());
    }

    #[test]
    fn a_failed_write_from_the_games_planning_leaves_the_old_pair() {
        let dir = tempfile::tempdir().unwrap();
        let (pln, old, new) = old_and_new(dir.path());
        let tmp = block(&pln);
        assert!(Carried::None.save(&new.plain_plan(), &pln, false).is_err());
        reads_as(&pln, &old);
        std::fs::remove_dir(tmp).unwrap();
        Carried::None.save(&new.plain_plan(), &pln, false).unwrap();
        assert!(!path_of(&pln).exists() && dir.path().join("a.orders.json.old").exists());
    }
}
