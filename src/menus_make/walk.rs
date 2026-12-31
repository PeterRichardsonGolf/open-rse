//! The screens' walk: tools/menus_extract.py's `Extractor`, one to one.

use std::collections::HashSet;

use super::code::Code;
use super::config::{Config, ScreenAt};
use super::emu::{Base, Emu, Event, Hook, Inline, Method, V, Value, ARENA, MOST_STEPS, STACK_TOP};
use super::spec;

const STATIC_STEPS: u32 = 20_000;

/// Sets the emulator's hooks
pub fn hooks(e: &mut Emu, cfg: &Config) {
    e.hooks = [
        ("OP_NEW", Hook::New),
        ("STR_ASSIGN", Hook::Assign),
        ("STR_ASSIGN2", Hook::Assign),
        ("STR_COPY", Hook::Copy),
        ("STR_COPY2", Hook::Copy),
        ("FILE_FIND", Hook::Find),
        ("FONT_GET", Hook::Font),
        ("STRTAB", Hook::Strtab),
        ("SURFACE_LOAD", Hook::Surface),
        ("COLORS", Hook::Colors),
        ("REPLAY_RUNNING", Hook::Replay),
        ("COLOUR_STORE", Hook::ColourStore),
    ]
    .into_iter()
    .map(|(name, h)| (cfg.api(name), h))
    .collect();
    e.file_find = cfg.api("FILE_FIND");
    e.desc_ctors = cfg.ctors.iter().filter(|(_, r)| matches!(**r, "button_desc" | "label_desc")).map(|(&a, _)| a).collect();
    e.vmethods = [
        ((Base::Colors, spec::COLOUR_SLOT), Method::Colour),
        ((Base::Colors, spec::COLOUR_OUT_SLOT), Method::Pops(2)),
        ((Base::Strtab, spec::STRTAB_SLOT), Method::Pops(2)),
    ]
    .into_iter()
    .collect();
}

pub fn run_static_init(e: &mut Emu, cfg: &Config) {
    let (lo, hi) = (cfg.get("static.lo"), cfg.get("static.hi"));
    let hi = hi.min(lo.saturating_add(4 * super::MOST_INITS));
    let mut a = lo.saturating_add(4);
    while a < hi && !e.spent {
        if let Some(f) = e.img.u32(a) {
            if f != 0 && e.img.is_code(f) {
                e.run(f, None, &[], STATIC_STEPS, None, STACK_TOP);
                e.events.clear();
            }
        }
        a = a.saturating_add(4);
    }
    e.events.clear();
}

/// Walks one screen's constructor and functions, `extra` walked as more of its build functions;
/// what it saw
pub fn run_screen(e: &mut Emu, cfg: &Config, code: &mut Code, sc: &ScreenAt, extra: Option<u32>) -> Vec<Event> {
    let spec_ = sc.spec;
    let mut build: HashSet<u32> = sc.build.iter().chain(&sc.inline).copied().chain(extra).collect();
    // the composites this screen makes (the walk of a screen with none stays as it was)
    let roots: Vec<u32> = std::iter::once(sc.ctor).chain(extra).chain(sc.build.iter().copied()).chain(sc.after.iter().copied()).collect();
    let mut comps: HashSet<u32> = code.widget_classes(&roots, sc.ctor).into_iter().filter(|f| cfg.composites.contains_key(f)).collect();
    let cbuild: HashSet<u32> = comps.iter().flat_map(|&c| code.composite_builders(c)).collect();
    build.extend(code.composite_leads(&roots, &comps));
    let parts: HashSet<u32> = if comps.is_empty() { HashSet::new() } else { cfg.parts.keys().copied().collect() };
    let (lo, hi) = code.widget_library();
    let painted: HashSet<u32> = comps.iter().copied().filter(|c| cfg.composites[c].painted).collect();
    comps.retain(|c| !painted.contains(c));
    let container = cfg.api("CONTAINER");
    e.ctors = cfg.ctors.keys().copied().chain([container]).chain(painted).collect();
    e.returns_this = comps.union(&parts).copied().collect();
    e.max_depth = if comps.is_empty() { 3 } else { 6 };
    e.real_vtables = !comps.is_empty();
    // +0xc = lookup(key) -> the 16-bit pixel word: only where composites are walked
    if comps.is_empty() {
        e.vmethods.remove(&(Base::Colors, spec::COLOUR_WORD_SLOT));
    } else {
        e.vmethods.insert((Base::Colors, spec::COLOUR_WORD_SLOT), Method::Colour);
    }
    e.inline = Some(Inline { build, comps, cbuild, parts, comp_objs: HashSet::new(), lo, hi });
    // a fresh stack and a fresh `this` for each screen
    e.mem.retain(|k, _| match k {
        V::Int(k) => !(0x7E00_0000..0x7F00_0100).contains(k),
        V::Ptr(base, _) => *base == Base::Parent,
        _ => true,
    });
    e.events.clear();
    e.desc_snaps.clear();
    e.centred = spec_.centred.is_some();
    e.surface_names.clear();
    let app = Some(V::Int(cfg.api("APP")));
    if e.centred {
        // the display reads as 0 by 0 too
        e.store(&app, Some(V::ptr(Base::App)), 4);
        e.store(&V::ptr(Base::App).at(4), Some(V::ptr(Base::Display)), 4);
        for off in spec::DISPLAY_SIZE_FIELDS {
            e.store(&V::ptr(Base::Display).at(off), Some(V::Int(0)), 4);
        }
    }
    let args: Vec<Value> = match spec_.args {
        Some(a) => a.iter().map(|&a| Some(V::Int(a))).collect(),
        None => vec![Some(V::Int(0)), Some(V::Int(0x10))],
    };
    let args: Vec<Value> = std::iter::once(Some(V::ptr(Base::Parent))).chain(args).collect();
    let this = Some(V::ptr(Base::This));
    e.run(sc.ctor, this.clone(), &args, MOST_STEPS, None, STACK_TOP);
    for &p in sc.paint.iter().chain(&sc.after) {
        e.run(p, this.clone(), &[], MOST_STEPS, None, STACK_TOP);
    }
    if let Some(app) = app {
        e.mem.remove(&app);
    }
    e.centred = false;
    std::mem::take(&mut e.events)
}

const _: () = assert!(ARENA < STACK_TOP);
