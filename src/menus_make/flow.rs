//! What the screens' buttons, keys and pages do, read from the code: tools/menus_extract.py's flow
//! readers, one to one.

use std::collections::HashMap;

use super::config::{Config, ScreenAt};
use super::emu::{Base, Emu, V, Value};
use super::image::Image;
use super::interpret::{bmp, key, Screen};
use super::spec;
use super::value::{Table, Val};
use super::x86::{Insn, Opd};

/// The most instructions read along one path
const PATH: usize = 400;
/// The longest handler swept for its keys
const HANDLER: u32 = 100_000;

pub fn decode(img: &Image, a: u32) -> Result<Insn, String> {
    img.decode(a).map_err(|_| "a screen's handler has code that does not read".to_string())
}

/// Decodes each case of the main menu's button switch: the mode it sets or what it opens
pub fn main_menu_flow(cfg: &Config, img: &Image, sc: &ScreenAt, cases: u32) -> Result<Table, String> {
    let mut flow = Table::default();
    for k in 0..cases {
        let mut a = img.u32(sc.at("handler.table").wrapping_add(4 * k)).unwrap_or(0);
        let mut act: Option<String> = None;
        for _ in 0..200 {
            let i = decode(img, a)?;
            if let (true, Opd::Mem { disp, .. }, Opd::Imm(m)) = (i.op == "mov", i.at(0), i.at(1)) {
                if disp == spec::MODE_FIELD {
                    let m = m as u32;
                    let name = cfg.game.shell_modes.iter().find(|x| x.0 == m).map(|x| x.1.to_string());
                    let name = name.unwrap_or_else(|| format!("mode_{m}"));
                    act = Some(format!("goto {name}"));
                }
            }
            if i.op == "call" {
                let t = i.rel();
                if t == Some(cfg.get("flow.options")) {
                    act = Some("open options".to_string());
                }
                if t == Some(cfg.get("flow.replays")) {
                    act = Some("open replays".to_string());
                }
                if t == Some(cfg.get("flow.quit")) {
                    act = Some("quit".to_string());
                }
            }
            if i.op == "ret" || act.is_some() {
                break;
            }
            a = i.next();
        }
        flow.set(&k.to_string(), act.unwrap_or_else(|| "none".to_string()));
    }
    Ok(flow)
}

/// The widget fields a block of the page switch shows, and the tab whose text is the title
fn shown_fields(img: &Image, start: u32, stop_at: &[u32], ebp_field: i64) -> Result<(Vec<i64>, Option<i64>), String> {
    let (mut shown, mut title) = (Vec::new(), None);
    let mut a = start;
    let mut held: HashMap<u8, i64> = HashMap::new(); // register -> field loaded into it
    let mut tables: HashMap<u8, i64> = HashMap::new(); // register -> field whose vtable it holds
    for _ in 0..PATH {
        let i = decode(img, a)?;
        match (i.op, i.at(0), i.at(1)) {
            ("mov", Opd::Reg(dst, _), Opd::Mem { base, index: None, disp, .. }) => {
                let of = base.and_then(|b| held.get(&b).copied());
                if base == Some(super::x86::ESI) {
                    held.insert(dst, disp);
                } else if base == Some(super::x86::EBP) && disp == 0 {
                    held.insert(dst, ebp_field);
                } else if of.is_some() && disp == spec::TAB_TEXT {
                    title = of;
                    held.remove(&dst);
                } else if let (Some(f), 0) = (of, disp) {
                    tables.insert(dst, f);
                } else {
                    held.remove(&dst);
                }
            }
            ("calli", Opd::Mem { base: Some(b), disp, .. }, _) if disp == spec::SHOW_SLOT => {
                if let Some(&f) = tables.get(&b) {
                    shown.push(f);
                }
            }
            _ => {}
        }
        let last = stop_at.last().copied().unwrap_or(0);
        if let Some(t) = i.rel().filter(|t| i.op == "jmp" && stop_at.contains(t)) {
            // a block that ends `mov ecx, [esi+f]; jmp tail` shows f in the tail
            if Some(&t) == stop_at.first() {
                if let Some(&f) = held.get(&super::x86::ECX) {
                    shown.push(f);
                }
            }
            break;
        }
        if i.addr >= last || i.op == "ret" {
            break;
        }
        a = i.next();
    }
    Ok((shown, title))
}

/// Which page of the options window each widget belongs to
pub fn options_pages(cfg: &Config, img: &Image, e: &Emu, s: &mut Screen) -> Result<Val, String> {
    // the fields of the window object hold its widgets
    let mut field_of: HashMap<i64, usize> = HashMap::new();
    for (k, (v, _)) in &e.mem {
        if let V::Ptr(Base::This, off) = k {
            if v.as_ref().and_then(V::int).is_none() {
                if let Some(&w) = s.by_obj.get(v) {
                    field_of.insert(*off, w);
                }
            }
        }
    }
    let (always, _) = shown_fields(img, cfg.get("options.always0"), &[cfg.get("options.always1")], cfg.game.options_ebp)?;
    let end = [cfg.get("options.end0"), cfg.get("options.end1")];
    let mut pages = Vec::new();
    for case in 0..cfg.game.options_cases {
        let start = img.u32(cfg.get("options.table").wrapping_add(4 * case)).unwrap_or(0);
        let (shown, title) = shown_fields(img, start, &end, cfg.game.options_ebp)?;
        let tab = title.and_then(|t| field_of.get(&t)).map(|&w| &s.all[w].t);
        let name = tab.and_then(|t| t.str("text_key")).filter(|k| !k.is_empty()).map(str::to_string).unwrap_or_else(|| format!("page_{case}"));
        let title_key = tab.and_then(|t| t.get("text_key")).cloned().unwrap_or(Val::Null);
        let id = tab.and_then(|t| t.get("id")).cloned().unwrap_or(Val::Null);
        pages.push((case, name.replace("OMW_", "").to_lowercase(), title_key, id, shown));
    }
    for f in &always {
        if let Some(&w) = field_of.get(f) {
            s.all[w].t.set("page", "all");
        }
    }
    for (_, name, _, _, fields) in &pages {
        for f in fields {
            if let Some(&w) = field_of.get(f) {
                if s.all[w].t.get("page").is_none() {
                    s.all[w].t.set("page", name.as_str());
                }
            }
        }
    }
    // shown by no page block: a label is hidden by the switch and only shown by name, so it is on none; the row frames
    // are never hidden either, so they are on every page
    for &w in field_of.values() {
        let page = if s.all[w].t.str("kind") == Some("label") { "none" } else { "all" };
        s.all[w].t.set_default("page", page);
    }
    Ok(Val::List(
        pages
            .into_iter()
            .map(|(number, name, title_key, tab, fields)| {
                let mut t = Table::default();
                t.set("number", i64::from(number));
                t.set("name", name);
                t.set("title_key", title_key);
                t.set("tab", tab);
                t.set("widgets", fields.iter().filter(|f| field_of.contains_key(f)).count() as i64);
                Val::Table(t)
            })
            .collect(),
    ))
}

/// The string-table key a string object of the walked window holds (its char* at `field`)
pub fn this_text_key(e: &Emu, field: i64) -> Option<String> {
    key(&e.cstr(&e.load(&Some(V::Ptr(Base::This, field)), 4)))
}

/// What each button of a window like the quick menu does, read from its event handler
pub fn button_flow(e: &Emu, sc: &ScreenAt, results: &[(u32, &str)], ids: &[i64]) -> Result<Table, String> {
    let img = e.img;
    let prompt_text = sc.at("buttons.prompt_text");
    let name = |n: i64| results.iter().find(|r| i64::from(r.0) == n).map(|r| r.1.to_string()).unwrap_or_else(|| n.to_string());
    // registers the handler sets before its switch
    let mut regs0: HashMap<u8, i64> = HashMap::new();
    let (mut a, switch) = (sc.at("buttons.handler"), sc.at("buttons.switch"));
    let mut left = HANDLER;
    while a < switch && left > 0 {
        left -= 1;
        let i = decode(img, a)?;
        if let ("mov", Opd::Reg(r, _), Opd::Imm(v)) = (i.op, i.at(0), i.at(1)) {
            regs0.insert(r, v);
        }
        a = i.next();
    }
    let mut flow = Table::default();
    for &k in ids {
        let mut a = img.u32((i64::from(sc.at("buttons.table")) + 4 * k) as u32).unwrap_or(0);
        let mut regs = regs0.clone();
        let (mut field, mut result, mut mode, mut prompt) = (None, None, None, None);
        for _ in 0..60 {
            let i = decode(img, a)?;
            match (i.op, i.at(0), i.at(1)) {
                ("mov", Opd::Reg(r, _), Opd::Imm(v)) => {
                    regs.insert(r, v);
                }
                ("mov", Opd::Reg(..), Opd::Mem { base: Some(super::x86::ESI), disp, .. }) => field = Some(disp),
                ("mov", Opd::Mem { base, disp, .. }, src) if disp == spec::RESULT_FIELD || disp == spec::PROMPT_MODE_FIELD => {
                    let v = match src {
                        Opd::Imm(v) => Some(v),
                        Opd::Reg(r, _) => regs.get(&r).copied(),
                        _ => None,
                    };
                    if disp == spec::RESULT_FIELD && base == Some(super::x86::ESI) {
                        result = v;
                    } else if disp == spec::PROMPT_MODE_FIELD {
                        mode = v;
                    }
                }
                ("call", Opd::Rel(t), _) if t == prompt_text => prompt = field, // the text pushed is the last field read
                _ => {}
            }
            if i.op == "ret" || (i.op == "jmp" && result.is_some()) {
                break;
            }
            a = i.next();
        }
        let what = match (prompt, mode, result) {
            (Some(p), Some(mode), _) => format!("prompt {} {}", this_text_key(e, p).unwrap_or_else(|| "None".to_string()), name(mode)),
            (_, _, Some(r)) => name(r),
            _ => "none".to_string(),
        };
        flow.set(&k.to_string(), what);
    }
    Ok(flow)
}

/// Which button a key acts as in a window's handler
pub fn key_buttons(img: &Image, handler: u32, end: u32) -> Result<Table, String> {
    let mut keys = Table::default();
    let (mut a, mut code) = (handler, 0i64);
    let named = |c: i64| spec::KEY_NAMES.iter().find(|k| i64::from(k.0) == c).map(|k| k.1);
    for _ in 0..end.saturating_sub(handler).min(HANDLER) {
        if a >= end {
            break;
        }
        let i = decode(img, a)?;
        match (i.op, i.at(0), i.at(1)) {
            ("cmp", _, Opd::Imm(v)) if named(v).is_some() => code = v,
            ("sub", Opd::Reg(..), Opd::Imm(v)) if v >= i64::from(spec::KEY_SUB_LEAST) => code = code.wrapping_add(v),
            ("je", Opd::Rel(mut t), _) => {
                if let Some(name) = named(code).filter(|n| !keys.has(n)) {
                    let mut pushed = Vec::new();
                    for _ in 0..8 {
                        let j = decode(img, t)?;
                        if let ("push", Opd::Imm(v)) = (j.op, j.at(0)) {
                            pushed.push(v);
                        }
                        if let ("calli", Opd::Mem { disp, .. }) = (j.op, j.at(0)) {
                            if disp == spec::KEY_RESEND_SLOT {
                                if pushed.len() == 3 && pushed[2] == i64::from(spec::KEY_EVENT) {
                                    keys.set(name, pushed[1]);
                                }
                                break;
                            }
                        }
                        t = j.next();
                    }
                }
            }
            _ => {}
        }
        a = i.next();
    }
    Ok(keys)
}

/// Puts each widget of a page with tabbed panels in its panel; `sites` are the widgets' call sites
pub fn tag_panels(e: &Emu, sc: &ScreenAt, s: &mut Screen) {
    let Some(panels) = sc.spec.panels else { return };
    let sites: Vec<u32> = (0..panels.sites.len()).map(|k| sc.at(&format!("site.{k}"))).collect();
    let mut seen: HashMap<u32, u32> = HashMap::new();
    for &i in &s.widgets {
        let t = &mut s.all[i].t;
        let site = t.str("at").and_then(|a| u32::from_str_radix(a.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
        let k = *seen.entry(site).and_modify(|k| *k += 1).or_insert(0);
        // the last of two sites at one address stands, as in the Python's dict
        let place = sites.iter().rposition(|&a| a == site).and_then(|si| panels.sites[si].widgets.iter().find(|w| w.0 == k).map(|w| (si, *w)));
        match place {
            Some((si, (_, name, table, rule))) => {
                t.set("panel", name);
                if table {
                    let at = sc.at(&format!("site.{si}.table.{k}"));
                    let word = |a: u32| e.load(&Some(V::Int(a)), 4);
                    if let (Some(V::Int(x)), Some(V::Int(y))) = (word(at), word(at.wrapping_add(4))) {
                        t.set("x", super::emu::signed(x));
                        t.set("y", super::emu::signed(y));
                    }
                }
                if let Some(rule) = rule {
                    t.set("rule", rule);
                }
            }
            None => {
                let id = t.int("id");
                let name = id.and_then(|id| panels.ids.iter().find(|(_, lo, hi)| (*lo..=*hi).contains(&id))).map_or("all", |x| x.0);
                t.set("panel", name);
            }
        }
    }
}

/// How many entries a table of slide names holds: names alike in length and in all but digits
fn slide_count(img: &Image, table: u32) -> u32 {
    let name = |k: u32| img.cstr(img.u32(table.wrapping_add(4 * k)).unwrap_or(0));
    let shape = |s: &str| s.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect::<String>();
    let first = shape(&name(0).unwrap_or_default());
    let mut n = 0;
    while n < 1000 && name(n).filter(|s| !s.is_empty()).is_some_and(|s| shape(&s) == first) {
        n += 1;
    }
    n
}

fn slides(img: &Image, names: u32, times: u32) -> Val {
    Val::List(
        (0..slide_count(img, names))
            .map(|k| {
                let mut t = Table::default();
                t.set("bitmap", bmp(img.cstr(img.u32(names.wrapping_add(4 * k)).unwrap_or(0))));
                t.set("ms", img.u32(times.wrapping_add(4 * k)).map(i64::from));
                Val::Table(t)
            })
            .collect(),
    )
}

pub fn credit_slides(img: &Image, sc: &ScreenAt) -> Table {
    let mut t = Table::default();
    t.set("short", slides(img, sc.at("slides.names"), sc.at("slides.times")));
    if sc.spec.long_slides {
        t.set("long", slides(img, sc.at("slides.alt_names"), sc.at("slides.alt_times")));
    }
    t
}

/// A global's value as the walk left it
pub fn global(e: &Emu, a: u32) -> Value {
    e.load(&Some(V::Int(a)), 4)
}
