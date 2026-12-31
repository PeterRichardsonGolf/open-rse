//! The calls a walk saw, turned into widgets: tools/menus_extract.py's `Screen`, one to one.

use std::collections::{HashMap, HashSet};

use super::code::Code;
use super::config::{Config, ScreenAt};
use super::emu::{signed, Emu, Event, Kind, V, Value};
use super::spec;
use super::value::{Table, Val};

type Text = Option<String>;

pub fn int(v: &Value) -> Option<i64> {
    v.as_ref().and_then(V::int).map(signed)
}

fn file(s: &Text) -> Text {
    s.as_ref().map(|s| s.strip_prefix("FILE:").unwrap_or(s).to_string())
}

pub fn key(s: &Text) -> Text {
    s.as_deref().and_then(|s| s.strip_prefix('@')).filter(|k| !k.is_empty()).map(str::to_string)
}

/// A bitmap's name without `.bmp`
pub fn bmp(s: Text) -> Text {
    s.map(|s| {
        let n = s.len();
        if n >= 4 && s.is_char_boundary(n - 4) && s[n - 4..].eq_ignore_ascii_case(".bmp") {
            s[..n - 4].to_string()
        } else {
            s
        }
    })
}

fn colour(v: &Value) -> Text {
    match v {
        Some(V::Str(t)) if t.kind == Kind::Colour => t.s.clone(),
        _ => None,
    }
}

fn font(v: &Value) -> Text {
    match v {
        Some(V::Str(t)) => t.s.clone(),
        _ => None,
    }
}

fn some(s: &Text) -> Option<&str> {
    s.as_deref().filter(|s| !s.is_empty())
}

fn ints(a: &[Value]) -> Val {
    Val::List(a.iter().map(|x| Val::from(int(x))).collect())
}

fn colours(a: &[Value], n: usize) -> Option<Val> {
    let c: Vec<Text> = a.iter().take(n).map(colour).collect();
    c.iter().all(|c| some(c).is_some()).then(|| Val::List(c.into_iter().map(Val::from).collect()))
}

/// A widget with what the walk knows of it beside what is written
#[derive(Default)]
pub struct Widget {
    pub t: Table,
    /// Its object
    obj: Option<Value>,
    /// The composite it is a child of
    comp: Option<usize>,
    composite: bool,
    child: bool,
}

#[derive(Default)]
pub struct Screen {
    pub all: Vec<Widget>,
    pub widgets: Vec<usize>,
    pub composites: Vec<usize>,
    pub children: Vec<usize>,
    pub by_obj: HashMap<Value, usize>,
    pub surfaces: Vec<Table>,
    pub loaded: Vec<Text>,
    pub prompts: Vec<Table>,
    pub ctor_calls: u32,
}

impl Screen {
    pub fn tables(&self, ids: &[usize]) -> Vec<Table> {
        ids.iter().map(|&i| self.all[i].t.clone()).collect()
    }

    fn add(&mut self, w: Widget) -> usize {
        self.all.push(w);
        self.all.len() - 1
    }
}

struct Run<'e, 'i, 'a> {
    e: &'e mut Emu<'i, 'a>,
    s: Screen,
    /// RSC_* colour keys named since the last widget
    rsc: Vec<String>,
}

/// What a slot of a virtual call is called on
fn vslot(e: &Emu, pc: u32, target: &Value, ecx: &Value) -> Option<(Value, i64)> {
    if let Some(V::VMethod(obj, slot)) = target {
        return Some((Some((**obj).clone()), *slot));
    }
    match e.img.decode(pc).ok()?.at(0) {
        super::x86::Opd::Mem { index: None, disp, .. } => Some((ecx.clone(), disp)),
        _ => None,
    }
}

/// Turns the events of one screen's walk into its widgets
pub fn interpret(e: &mut Emu, cfg: &Config, code: &mut Code, sc: &ScreenAt, events: Vec<Event>) -> Screen {
    let cbuild: HashSet<u32> = cfg.composites.keys().flat_map(|&c| code.composite_builders(c)).collect();
    let prompt_ctor = cfg.screen("prompt").map_or(0, |s| s.ctor);
    let prompt_text = cfg.screen("quick_menu").map_or(0, |s| s.at("buttons.prompt_text"));
    let api = |n: &str| cfg.api(n);
    let (assign, assign2, find, load) = (api("STR_ASSIGN"), api("STR_ASSIGN2"), api("FILE_FIND"), api("SURFACE_LOAD"));
    let mut run = Run { e, s: Screen::default(), rsc: Vec::new() };
    let mut part_by_obj: HashMap<Value, usize> = HashMap::new();
    // (function, composite) for each composite function being walked
    let mut inside: Vec<(u32, Option<usize>)> = Vec::new();
    let mut comp_by_obj: HashMap<Value, usize> = HashMap::new();
    for (n_ev, ev) in events.iter().enumerate() {
        let detail = sc.spec.detail;
        match ev {
            Event::Enter { t, ecx, args } if cfg.parts.contains_key(t) => {
                let p = cfg.parts[t];
                let comp = inside.last().and_then(|x| x.1);
                let mut w = Widget { obj: Some(ecx.clone()), comp, child: true, ..Default::default() };
                w.t.set("kind", p.kind);
                for &(k, name) in p.args {
                    if let Some(v) = args.get(k).and_then(int) {
                        w.t.set(name, v);
                    }
                }
                if let Some(c) = comp {
                    let comp = &mut run.s.all[c].t;
                    w.t.set("slot", comp.get("id").cloned().unwrap_or(Val::Null));
                    w.t.set("slot_class", comp.get("class").cloned().unwrap_or(Val::Null));
                    comp.set("children", comp.int("children").unwrap_or(0) + 1);
                }
                let i = run.s.add(w);
                part_by_obj.insert(ecx.clone(), i);
                run.s.children.push(i);
                inside.push((*t, comp));
                continue;
            }
            Event::Call { t, ecx, args, rs, .. } if cfg.part_setters.contains_key(t) && part_by_obj.contains_key(ecx) => {
                let name = cfg.part_setters[t];
                let v = if name.starts_with("colour") { args.first().and_then(colour) } else { bmp(file(&rs.first().cloned().flatten())) };
                if some(&v).is_some() {
                    run.s.all[part_by_obj[ecx]].t.set(name, v);
                }
                continue;
            }
            Event::Call { t, ecx, rs, .. } if *t == find && inside.last().is_some_and(|x| cfg.parts.contains_key(&x.0)) => {
                // the art the part's constructor loads before any setter changes it
                let w = part_by_obj.get(ecx).copied().or_else(|| run.s.children.iter().rev().copied().find(|&i| run.s.all[i].obj.as_ref().is_some_and(Option::is_some)));
                if let (Some(w), Some(name)) = (w, rs.first()) {
                    if some(name).is_some() && !run.s.all[w].t.has("bitmap") {
                        run.s.all[w].t.set("bitmap", bmp(file(name)));
                    }
                }
                continue;
            }
            Event::Enter { t, ecx, args } => {
                if let Some(&c) = comp_by_obj.get(ecx) {
                    let class = run.s.all[c].t.str("class").unwrap_or("").to_string();
                    let name = cfg.composite_setters.get(t).copied().filter(|n| spec::COMPOSITES.iter().any(|x| x.class == class && x.setters.contains(n)));
                    if let (Some(name), Some(v)) = (name, args.first().and_then(colour)) {
                        run.s.all[c].t.set(name, v);
                    }
                }
                if cfg.composites.contains_key(t) || cbuild.contains(t) {
                    if let Some(comp) = cfg.composites.get(t) {
                        let mut w = Widget { obj: Some(ecx.clone()), composite: true, ..Default::default() };
                        w.t.set("class", comp.class);
                        w.t.set("id", args.get(1).and_then(int));
                        w.t.set("children", 0);
                        if let Some((x, y)) = comp.place {
                            if let (Some(x), Some(y)) = (args.get(x).and_then(int), args.get(y).and_then(int)) {
                                w.t.set("x", x);
                                w.t.set("y", y);
                            }
                        }
                        for &(k, name) in comp.args {
                            if let Some(v) = args.get(k).and_then(int) {
                                w.t.set(name, v);
                            }
                        }
                        if comp.place.is_some() && w.t.int("x") == Some(0) && w.t.int("y") == Some(0) {
                            // made at the corner and placed when its panel shows
                            w.t.set("placed_later", true);
                        }
                        let i = run.s.add(w);
                        run.s.composites.push(i);
                        comp_by_obj.insert(ecx.clone(), i);
                    }
                    inside.push((*t, comp_by_obj.get(ecx).copied()));
                    continue;
                }
            }
            Event::Leave { t } if inside.last().is_some_and(|x| x.0 == *t) => {
                inside.pop();
                continue;
            }
            Event::Stop if !inside.is_empty() => continue,
            _ => {}
        }
        let comp = inside.last().and_then(|x| x.1);
        match ev {
            Event::Call { t, ecx, args, .. } if cfg.composites.get(t).is_some_and(|c| c.painted) => {
                let mut w = Widget { obj: Some(ecx.clone()), composite: true, ..Default::default() };
                w.t.set("class", cfg.composites[t].class);
                w.t.set("id", args.get(1).and_then(int));
                w.t.set("painted", true);
                w.t.set("children", 0);
                let i = run.s.add(w);
                run.s.composites.push(i);
                comp_by_obj.insert(ecx.clone(), i);
                continue;
            }
            Event::Call { pc, t, ecx, args, rs } if comp.is_some() && cfg.ctors.contains_key(t) => {
                let made = run.make(cfg.ctors[t], *pc, args, rs, n_ev);
                run.rsc.clear();
                if let (Some(mut w), Some(c)) = (made, comp) {
                    let kind = w.str("kind").unwrap_or("").to_string();
                    let n = run.s.children.iter().filter(|&&k| run.s.all[k].comp == comp && run.s.all[k].t.str("kind") == Some(&kind)).count();
                    let parent = &mut run.s.all[c].t;
                    w.set("slot", parent.get("id").cloned().unwrap_or(Val::Null));
                    w.set("slot_index", n as i64);
                    parent.set("children", parent.int("children").unwrap_or(0) + 1);
                    let i = run.s.add(Widget { t: w, comp, child: true, ..Default::default() });
                    run.s.children.push(i);
                    run.s.by_obj.insert(ecx.clone(), i);
                }
                continue;
            }
            Event::VCall { pc, target, ecx, args } if !args.is_empty() => {
                let vs = vslot(run.e, *pc, target, ecx).filter(|(_, slot)| [spec::SIZE_SLOT, spec::MOVE_SLOT, spec::LAYER_SLOT].contains(slot));
                if let Some((obj, slot)) = vs {
                    // a composite or one of its children placed, sized or put in a draw layer
                    let w = comp_by_obj.get(&obj).or_else(|| run.s.by_obj.get(&obj)).copied();
                    if let Some(w) = w.filter(|&w| run.s.all[w].composite || run.s.all[w].child) {
                        let a: Vec<Option<i64>> = args.iter().take(2).map(int).collect();
                        let t = &mut run.s.all[w].t;
                        if slot == spec::LAYER_SLOT && a[0].is_some() {
                            t.set("layer", a[0]);
                        } else if slot != spec::LAYER_SLOT {
                            if let [Some(x), Some(y)] = a.as_slice() {
                                let (k0, k1) = if slot == spec::MOVE_SLOT { ("x", "y") } else { ("w", "h") };
                                t.set(k0, *x);
                                t.set(k1, *y);
                            }
                        }
                        continue;
                    }
                }
            }
            _ => {}
        }
        match ev {
            Event::Call { pc, t, ecx, args, rs } => {
                let first = rs.first().cloned().flatten();
                if *t == assign || *t == assign2 {
                    if let Some(name) = first {
                        if name.starts_with("RSC_") {
                            run.rsc.push(name.clone());
                        }
                        // a dropdown's arrow button: its bitmap name is set after the colours
                        if name.to_ascii_lowercase().ends_with(".bmp") {
                            if let Some(&last) = run.s.widgets.last() {
                                if run.s.all[last].t.str("kind") == Some("dropdown") {
                                    run.s.all[last].t.set("arrow_bitmap", bmp(Some(name)));
                                }
                            }
                        }
                    }
                    continue;
                }
                if *t == find {
                    continue;
                }
                if *t == load {
                    let f = file(&first);
                    if some(&first).is_some() && some(&f).is_some() {
                        run.s.loaded.push(bmp(f));
                    }
                    continue;
                }
                if detail && *t == prompt_ctor {
                    // (parent, id, type, never-show box): the text follows in the setter's call
                    let mut p = Table::default();
                    p.set("id", args.get(1).and_then(int));
                    p.set("type", args.get(2).and_then(int));
                    run.s.prompts.push(p);
                    continue;
                }
                if detail && *t == prompt_text && !run.s.prompts.is_empty() {
                    if let (Some(k), Some(last)) = (key(&first), run.s.prompts.last_mut()) {
                        last.set("text_key", k);
                    }
                    continue;
                }
                if let Some(&role) = cfg.ctors.get(t) {
                    run.s.ctor_calls += 1;
                    if let Some(w) = run.make(role, *pc, args, rs, n_ev) {
                        let i = run.s.add(Widget { t: w, ..Default::default() });
                        run.s.widgets.push(i);
                        run.s.by_obj.insert(ecx.clone(), i);
                    }
                    run.rsc.clear();
                    continue;
                }
                if let (Some(&w), Some(&name)) = (run.s.by_obj.get(ecx), cfg.methods.get(t)) {
                    if name.starts_with("edit_") && name != "edit_flag" && !detail {
                        continue;
                    }
                    method(&mut run.s.all[w].t, name, args, rs);
                }
            }
            Event::VCall { target, args, .. } => {
                let Some(V::VMethod(obj, slot)) = target else { continue };
                let (slot, obj) = (*slot, Some((**obj).clone()));
                let surface = match &obj {
                    Some(V::Str(t)) if t.kind == Kind::Surface => Some(t.s.clone()),
                    _ => None,
                };
                let at = |k: usize| args.get(k).and_then(int);
                if let Some(name) = surface.as_ref().filter(|_| slot == spec::SURFACE_DRAW_SLOT && args.len() >= 2) {
                    let mut t = Table::default();
                    t.set("bitmap", bmp(name.clone()));
                    t.set("x", at(0));
                    t.set("y", at(1));
                    run.s.surfaces.push(t);
                } else if slot == spec::LAYER_SLOT && !args.is_empty() {
                    if let (Some(&w), Some(v)) = (run.s.by_obj.get(&obj), at(0)) {
                        run.s.all[w].t.set("layer", v);
                    }
                } else if detail && slot == spec::SIZE_SLOT && args.len() >= 2 {
                    // an edit box is made with no size
                    if let (Some(&w), Some(x), Some(y)) = (run.s.by_obj.get(&obj), at(0), at(1)) {
                        let t = &mut run.s.all[w].t;
                        if t.str("kind") == Some("edit_box") {
                            t.set("w", x);
                            t.set("h", y);
                        }
                    }
                } else if slot == spec::MOVE_SLOT && args.len() >= 2 {
                    // how the options window places its dropdowns and edit boxes
                    if let (Some(&w), Some(x), Some(y)) = (run.s.by_obj.get(&obj), at(0), at(1)) {
                        let t = &mut run.s.all[w].t;
                        if matches!(t.str("kind"), Some("dropdown" | "edit_box")) {
                            t.set("x", x);
                            t.set("y", y);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    finish(run.e, cfg, run.s)
}

/// The fields a part's or a composite's paint reads, the children's places and the centred lists
fn finish(e: &Emu, cfg: &Config, mut s: Screen) -> Screen {
    let ld = |o: &V, off: i64| int(&e.load(&o.at(off), 4));
    let fields = |o: &V, t: &mut Table, list: &[(&str, i64, usize)]| {
        for &(name, off, n) in list {
            let v: Vec<Option<i64>> = (0..n as i64).map(|k| ld(o, off + 4 * k)).collect();
            if v.iter().all(Option::is_some) {
                t.set(name, Val::List(v.into_iter().map(Val::from).collect()));
            }
        }
    };
    for &i in &s.children {
        let Some(Some(o)) = s.all[i].obj.take() else { continue };
        let t = &mut s.all[i].t;
        let Some(p) = cfg.parts.values().find(|p| t.str("kind") == Some(p.kind)) else { continue };
        fields(&o, t, p.fields);
        for &(name, off) in p.colours {
            // a setter's colour stands over the constructor's
            if !t.has(name) {
                if let Some(c) = colour(&e.load(&o.at(off), 2)) {
                    t.set(name, c);
                }
            }
        }
    }
    for &i in &s.composites {
        let Some(Some(o)) = s.all[i].obj.take() else { continue };
        let t = &mut s.all[i].t;
        let Some(c) = cfg.composites.values().find(|c| t.str("class") == Some(c.class)) else { continue };
        fields(&o, t, c.fields);
        for &(name, off) in c.colours {
            if !t.has(name) {
                if let Some(col) = colour(&e.load(&o.at(off), 2)) {
                    t.set(name, col);
                }
            }
        }
        for &(name, off) in c.names {
            if let Some(V::Str(v)) = e.load(&o.at(off), 4) {
                if some(&v.s).is_some() {
                    t.set(name, if v.kind == Kind::Surface { bmp(file(&v.s)) } else { v.s.clone() });
                }
            }
        }
    }
    // children sit at offsets from their composite's corner: keep the offset, place them
    for &i in &s.children {
        let Some(c) = s.all[i].comp else { continue };
        let (cx, cy, list) = (s.all[c].t.int("x"), s.all[c].t.int("y"), s.all[c].t.str("class") == Some("roster_list"));
        let t = &mut s.all[i].t;
        if list && t.int("index").is_some_and(|v| v != 0) {
            // the list stacks its rows below one another
            t.remove("y");
        }
        // built on the stack: its address means nothing outside the walk
        if t.str("descriptor").is_some_and(|d| d.starts_with("0x7e")) {
            t.remove("descriptor");
        }
        match (t.int("x"), t.int("y")) {
            (Some(x), Some(y)) => {
                t.set("rel", Val::List(vec![x.into(), y.into()]));
                if let (Some(cx), Some(cy)) = (cx, cy) {
                    t.set("x", cx + x);
                    t.set("y", cy + y);
                }
            }
            (Some(x), None) => {
                if let Some(cx) = cx {
                    t.set("x", cx + x);
                }
            }
            _ => {}
        }
        if t.int("w") == Some(-1) && t.int("h") == Some(-1) {
            // (-1, -1): the bitmap's own size
            t.remove("w");
            t.remove("h");
        }
    }
    // a list whose lines are centred in its area: a flag byte its builder sets
    for (obj, &w) in &s.by_obj {
        if s.all[w].t.str("kind") != Some("list") {
            continue;
        }
        let Some(field) = cfg.game.list_centred else { break };
        if let Some(V::Int(v)) = e.load(&obj.as_ref().and_then(|o| o.at(field)), 1) {
            if v & 0xFF != 0 {
                s.all[w].t.set("list_centred", true);
            }
        }
    }
    s
}

impl Run<'_, '_, '_> {
    fn make(&mut self, role: &str, pc: u32, a: &[Value], rs: &[Text], n_ev: usize) -> Option<Table> {
        let mut w = Table::default();
        w.set("kind", role);
        w.set("at", format!("{pc:#x}"));
        let n = |k: usize| a.get(k).and_then(int);
        let r = |k: usize| rs.get(k).cloned().flatten();
        let v = |k: usize| a.get(k).cloned().flatten();
        if role == "button_desc" || role == "label_desc" {
            return self.descriptor(role, w, v(0), n_ev);
        }
        let mut set = |k: &str, x: Val| w.set(k, x);
        match role {
            "button" => {
                set("id", n(1).into());
                set("x", n(2).into());
                set("y", n(3).into());
                set("bitmap", bmp(file(&r(4))).into());
                set("frames", n(5).into());
                set("type", n(6).into());
            }
            "text_button" => {
                set("id", n(1).into());
                set("x", n(2).into());
                set("y", n(3).into());
                set("bitmap", bmp(file(&r(4))).into());
                set("frames", n(5).into());
                set("font", font(&v(6)).into());
                set("text_key", key(&r(8)).into());
                set("colour_normal", colour(&v(9)).into());
                set("colour_highlighted", colour(&v(10)).into());
                set("colour_pressed", colour(&v(11)).into());
                set("type", n(12).into());
            }
            "bitmap" => {
                set("id", n(1).into());
                set("x", n(2).into());
                set("y", n(3).into());
                set("w", n(4).into());
                set("h", n(5).into());
                set("bitmap", bmp(file(&r(6))).into());
                set("frames", n(7).into());
            }
            "rect" | "frame" => {
                for (k, name) in ["id", "x", "y", "w", "h"].into_iter().enumerate() {
                    set(name, n(k + 1).into());
                }
            }
            "list" => {
                for (k, name) in ["id", "x", "y", "w", "h"].into_iter().enumerate() {
                    set(name, n(k + 1).into());
                }
                set("font", font(&v(6)).into());
                set("font_selected", font(&v(7)).into());
            }
            "edit_box" => {
                set("id", n(1).into());
                set("arg", n(2).into());
            }
            "dropdown" => {
                set("id", n(1).into());
                set("rows", n(2).into());
            }
            _ => {}
        }
        Some(w)
    }

    /// A widget descriptor
    fn descriptor(&mut self, role: &str, mut w: Table, d: Value, n_ev: usize) -> Option<Table> {
        let d = d?.int()?;
        let e = &*self.e;
        let snap = e.desc_snaps.get(&n_ev);
        let load = |k: u32| match snap {
            Some(s) => s.raw.get(k as usize).cloned().flatten(),
            None => e.load(&Some(V::Int(d.wrapping_add(4 * k))), 4),
        };
        let l = |k: u32| int(&load(k));
        // the text a dword points to as a char*
        let cs = |k: u32| match snap {
            Some(s) => s.txt.get(k as usize).and_then(|t| t.0.clone()),
            None => e.cstr(&load(k)),
        };
        // as a char* or a string object
        let tx = |k: u32| match snap {
            Some(s) => s.txt.get(k as usize).and_then(|t| t.0.clone().or_else(|| t.1.clone())),
            None => {
                let v = load(k);
                e.cstr(&v).or_else(|| v.as_ref().and_then(|_| e.strobj(&v)))
            }
        };
        let k = |n: u32| key(&tx(n));
        let flags = load(0)?.int()?;
        let has = |bit: u32| flags & bit != 0;
        let button = role == "button_desc";
        w.set("kind", if button { "button" } else { "label" });
        w.set("descriptor", format!("{d:#x}"));
        w.set("flags", format!("{flags:#x}"));
        w.set("id", l(2));
        // 0x80 places the widget too: the bitmap setter takes the same x, y
        if has(4) || (button && has(0x80)) {
            w.set("x", l(3));
            w.set("y", l(4));
        }
        if has(8) {
            w.set("w", l(5));
            w.set("h", l(6));
        }
        if has(0x10) {
            if let Some(key) = k(7) {
                w.set("text_key", key);
            } else if let Some(t) = tx(7).filter(|t| !t.is_empty()) {
                w.set("text", t);
            }
        }
        if has(0x20) {
            w.set("font", cs(8));
        }
        if has(0x80) {
            w.set("bitmap", bmp(cs(10)));
            w.set("frames", l(11));
        }
        if button {
            if has(0x100) {
                w.set("type", l(12));
            }
            if has(0x400) {
                w.set("colour_normal", cs(14));
            }
            if has(0x800) {
                w.set("colour_pressed", cs(15));
            }
            if has(0x1000) {
                w.set("colour_highlighted", cs(16));
            }
            if has(0x4000) {
                w.set("text_offset", Val::List(vec![l(19).into(), l(20).into()]));
            }
            if has(0x8000) {
                if let Some(key) = k(21) {
                    w.set("tooltip_key", key);
                }
            }
        } else {
            if has(0x100) {
                w.set("style_d4", l(12));
            }
            if has(0x200) {
                w.set("style_d8", l(13));
            }
            for (bit, name, at) in [(0x400, "colour", 14), (0x800, "colour2", 15), (0x1000, "colour3", 16), (0x2000, "colour4", 17)] {
                if has(bit) {
                    w.set(name, cs(at));
                }
            }
        }
        if has(0x40) {
            w.set("char_gap", l(9));
        }
        Some(w)
    }
}

/// A widget's setter, as the walk saw it called
fn method(w: &mut Table, name: &str, a: &[Value], rs: &[Text]) {
    let r = |k: usize| rs.get(k).cloned().flatten();
    let n = |k: usize| a.get(k).and_then(int);
    let rest = |from: usize, to: usize| a.get(from.min(a.len())..to.min(a.len())).unwrap_or(&[]);
    match name {
        "sound" => {
            if let Some(s) = r(0).filter(|s| !s.is_empty()) {
                w.set("sound", s);
            }
        }
        "help" | "tooltip" => {
            let mut skip = 0;
            let mut k = key(&r(usize::from(name == "tooltip")));
            if name == "help" && k.is_none() {
                // some windows pass themselves first: (window, text, x, y, w, h)
                k = rs.iter().find_map(key);
                skip = usize::from(k.is_some());
            }
            if let Some(k) = k {
                w.set(&format!("{name}_key"), k);
            }
            if name == "help" {
                w.set("help_rect", ints(rest(1 + skip, 5 + skip)));
            }
        }
        "list_background" => w.set(name, bmp(r(0))),
        "list_highlight" => {
            w.set(name, bmp(r(0)));
            w.set("list_highlight_args", ints(rest(1, 4)));
        }
        "list_scroll_bitmaps" => w.set(name, Val::List((0..rs.len().min(3)).map(|k| Val::from(bmp(r(k)))).collect())),
        "list_scrollbar_rect" | "list_area" | "list_text_inset" => w.set(name, ints(a)),
        "set_bitmap" => w.set("bitmap", bmp(file(&r(0)))),
        "text_offset" => {
            if let (Some(x), Some(y)) = (n(0), n(1)) {
                w.set("text_offset", Val::List(vec![x.into(), y.into()]));
            }
        }
        "list_text" | "set_text" => {
            if let Some(k) = key(&r(0)) {
                w.set("text_key", k);
            }
        }
        "edit_bitmap" => w.set("bitmap", bmp(file(&r(0)))),
        "edit_colours" => {
            if let Some(c) = colours(a, 2) {
                w.set("colours", c);
            }
        }
        "edit_font" | "dropdown_font" => {
            if let Some(s) = r(0).filter(|s| !s.is_empty()) {
                w.set("font", s);
            }
        }
        "edit_max" => w.set("max_chars", n(0)),
        "dropdown_size" => {
            w.set("w", n(0));
            w.set("h", n(1));
        }
        "dropdown_add" => {
            let (list, item) = match key(&r(0)) {
                Some(k) => ("item_keys", Some(k)),
                None => ("items", r(0).filter(|s| !s.is_empty())),
            };
            if let Some(item) = item {
                let mut l = match w.get(list) {
                    Some(Val::List(l)) => l.clone(),
                    _ => Vec::new(),
                };
                l.push(item.into());
                w.set(list, Val::List(l));
            }
        }
        "list_colours" | "dropdown_colours" | "dropdown_text_colours" => {
            if let Some(c) = colours(a, if name == "dropdown_text_colours" { 2 } else { 3 }) {
                w.set(name, c);
            }
        }
        _ => {
            if let Some(which) = name.strip_prefix("button_colour_") {
                if let Some(c) = a.first().and_then(colour).filter(|c| !c.is_empty()) {
                    w.set(&format!("colour_{which}"), c);
                }
            } else if let Some(which) = name.strip_prefix("fade") {
                let mut fade = w.get("fade").map(|v| Table::from(v.clone())).unwrap_or_default();
                fade.set(which.get(1..).unwrap_or(""), n(0));
                w.set("fade", fade);
            }
        }
    }
}
