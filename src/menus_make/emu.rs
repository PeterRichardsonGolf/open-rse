//! tools/menus/emu.py, one to one: a path-following walk of the menu build code. It is not a CPU:
//! it keeps the values it can know, records each call with its arguments and never runs anything.
//! Its steps and its memory have a limit (`Emu::fuel`), so a strange file ends it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::image::Image;
use super::x86::{Insn, Opd, EAX, EBP, EBX, ECX, EDI, EDX, ESI, ESP};

const MASK: u32 = u32::MAX;
pub const STACK_TOP: u32 = 0x7F00_0000;
/// The most values the walk may keep at once
const MOST_CELLS: usize = 4_000_000;
/// The most arguments a call may be read with
const MOST_ARGS: usize = 4096;
/// The most one walk of one function takes
pub const MOST_STEPS: u32 = 200_000;

/// What a pointer points into
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Base {
    This,
    Parent,
    Heap(u32),
    Colors,
    Strtab,
    App,
    Display,
    Surface(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Colour,
    Font,
    Surface,
}

#[derive(Debug)]
pub struct Text {
    pub s: Option<String>,
    pub kind: Kind,
}

/// A value the walk can tell; one it cannot is `None` of `Value`
#[derive(Clone, Debug)]
pub enum V {
    Int(u32),
    Ptr(Base, i64),
    /// A string the code built. Two are the same only when they are one object
    Str(Rc<Text>),
    /// The vtable pointer read from an object's first dword
    Vt(Box<V>),
    VMethod(Box<V>, i64),
}

pub type Value = Option<V>;

impl V {
    pub fn str(s: Option<String>, kind: Kind) -> V {
        V::Str(Rc::new(Text { s, kind }))
    }

    pub fn int(&self) -> Option<u32> {
        match self {
            V::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn ptr(base: Base) -> V {
        V::Ptr(base, 0)
    }

    /// `self + off` for a pointer or an address
    pub fn at(&self, off: i64) -> Value {
        match self {
            V::Ptr(b, o) => Some(V::Ptr(*b, o.wrapping_add(off))),
            V::Int(v) => Some(V::Int((i64::from(*v)).wrapping_add(off) as u32)),
            _ => None,
        }
    }
}

impl PartialEq for V {
    fn eq(&self, other: &V) -> bool {
        match (self, other) {
            (V::Int(a), V::Int(b)) => a == b,
            (V::Ptr(a, i), V::Ptr(b, j)) => a == b && i == j,
            (V::Str(a), V::Str(b)) => Rc::ptr_eq(a, b),
            (V::Vt(a), V::Vt(b)) => a == b,
            (V::VMethod(a, i), V::VMethod(b, j)) => a == b && i == j,
            _ => false,
        }
    }
}

impl Eq for V {}

impl std::hash::Hash for V {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        std::mem::discriminant(self).hash(h);
        match self {
            V::Int(a) => a.hash(h),
            V::Ptr(a, i) => (a, i).hash(h),
            V::Str(a) => (Rc::as_ptr(a) as usize).hash(h),
            V::Vt(a) => a.hash(h),
            V::VMethod(a, i) => (a, i).hash(h),
        }
    }
}

/// What a hooked callee does: its arguments' count and its work
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    New,
    Assign,
    Copy,
    Find,
    Font,
    Strtab,
    Surface,
    Colors,
    Replay,
    ColourStore,
}

impl Hook {
    fn args(self) -> usize {
        match self {
            Hook::Strtab | Hook::Colors | Hook::Replay => 0,
            Hook::Surface | Hook::ColourStore => 2,
            _ => 1,
        }
    }
}

/// What a virtual call of a known slot does
#[derive(Clone, Copy, Debug)]
pub enum Method {
    /// Gives a colour for the key in its first argument
    Colour,
    /// Pops this many arguments
    Pops(usize),
}

#[derive(Debug)]
pub enum Event {
    Call { pc: u32, t: u32, ecx: Value, args: Vec<Value>, rs: Vec<Option<String>> },
    VCall { pc: u32, target: Value, ecx: Value, args: Vec<Value> },
    Enter { t: u32, ecx: Value, args: Vec<Value> },
    Leave { t: u32 },
    Stop,
}

/// Which callees the walk goes into (see the Python's `inline`)
#[derive(Default)]
pub struct Inline {
    pub build: HashSet<u32>,
    pub comps: HashSet<u32>,
    pub cbuild: HashSet<u32>,
    pub parts: HashSet<u32>,
    pub comp_objs: HashSet<V>,
    /// The widget library's span
    pub lo: u32,
    pub hi: u32,
}

impl Inline {
    fn takes(&mut self, t: u32, ecx: &Value) -> bool {
        if self.build.contains(&t) && matches!(ecx, Some(V::Ptr(Base::This, _))) {
            return true;
        }
        let Some(obj @ V::Ptr(Base::Heap(_), _)) = ecx else { return false };
        if self.comps.contains(&t) {
            self.comp_objs.insert(obj.clone());
            return true;
        }
        self.cbuild.contains(&t) || self.parts.contains(&t) || (self.comp_objs.contains(obj) && !(self.lo..self.hi).contains(&t))
    }
}

pub struct Emu<'i, 'a> {
    pub img: &'i Image<'a>,
    /// Keyed by address: `V::Int` or `V::Ptr` (or a string object's, never read back)
    pub mem: HashMap<V, (Value, u8)>,
    pub hooks: HashMap<u32, Hook>,
    argcount: HashMap<u32, u32>,
    heap_n: u32,
    pub events: Vec<Event>,
    pub ctors: HashSet<u32>,
    pub inline: Option<Inline>,
    pub vmethods: HashMap<(Base, i64), Method>,
    depth: u32,
    pub max_depth: u32,
    pub returns_this: HashSet<u32>,
    pub real_vtables: bool,
    /// Steps left for the whole extraction
    pub fuel: u64,
    /// The limit was reached: what the walk saw is not to be used
    pub spent: bool,

    // the strings the hooks and the event sink work with
    pub arena: u32,
    pub last_file: Option<String>,
    /// A screen placed around its centred background (see the Python's `h_surface`)
    pub centred: bool,
    pub surface_names: HashMap<V, Option<String>>,
    pub desc_snaps: HashMap<usize, Snap>,
    /// The key of the description constructors, whose argument is read as it is made
    pub desc_ctors: HashSet<u32>,
    pub file_find: u32,
}

/// A descriptor's dwords and, for each, the text it points to, as they were when it was made
pub struct Snap {
    pub raw: Vec<Value>,
    pub txt: Vec<(Option<String>, Option<String>)>,
}

pub const ARENA: u32 = 0x6000_0000;
/// The arena's end: strings past it are refused
const ARENA_END: u32 = ARENA + (64 << 20);

pub fn signed(v: u32) -> i64 {
    i64::from(v as i32)
}

impl<'i, 'a> Emu<'i, 'a> {
    pub fn new(img: &'i Image<'a>, fuel: u64) -> Emu<'i, 'a> {
        Emu {
            img,
            mem: HashMap::new(),
            hooks: HashMap::new(),
            argcount: HashMap::new(),
            heap_n: 0,
            events: Vec::new(),
            ctors: HashSet::new(),
            inline: None,
            vmethods: HashMap::new(),
            depth: 0,
            max_depth: 3,
            returns_this: HashSet::new(),
            real_vtables: false,
            fuel,
            spent: false,
            arena: ARENA,
            last_file: None,
            centred: false,
            surface_names: HashMap::new(),
            desc_snaps: HashMap::new(),
            desc_ctors: HashSet::new(),
            file_find: 0,
        }
    }

    /// Takes `n` from the limit; false when it is used up
    fn burn(&mut self, n: u64) -> bool {
        if self.fuel < n || self.mem.len() > MOST_CELLS {
            self.fuel = 0;
            self.spent = true;
            return false;
        }
        self.fuel -= n;
        true
    }

    fn addr(&self, op: Opd, r: &[Value; 8]) -> Value {
        let Opd::Mem { base, index, scale, disp, .. } = op else { return None };
        let mut a: Value = match base {
            None => Some(V::Int(disp as u32)),
            Some(b) => r[usize::from(b)].clone(),
        };
        if index.is_none() {
            if let Some(V::Vt(obj)) = &a {
                return Some(V::VMethod(obj.clone(), disp));
            }
        }
        if let Some(V::Str(_)) = a {
            return if disp == 0 && index.is_none() { a } else { None };
        }
        if base.is_some() {
            a = a?.at(disp);
        }
        if let Some(index) = index {
            let i = r[usize::from(index)].as_ref().and_then(V::int)?;
            a = a?.at(i64::from(i) * i64::from(scale));
        }
        a
    }

    pub fn load(&self, a: &Value, width: u8) -> Value {
        let a = a.as_ref()?;
        match a {
            V::VMethod(..) => return Some(a.clone()),
            // an object known only by name: its vtable
            V::Str(_) => return Some(V::Vt(Box::new(a.clone()))),
            _ => {}
        }
        if let Some((v, w)) = self.mem.get(a) {
            if *w == width {
                return v.clone();
            }
            return match v {
                Some(V::Int(v)) => Some(V::Int(cut(*v, width))),
                _ => None,
            };
        }
        match a {
            V::Ptr(_, 0) => Some(V::Vt(Box::new(a.clone()))),
            V::Int(a) if self.img.mapped(*a) => {
                let b = self.img.read(*a, usize::from(width));
                let v = if b.len() == usize::from(width) { b.iter().rev().fold(0u32, |v, &x| (v << 8) | u32::from(x)) } else { 0 };
                Some(V::Int(v))
            }
            _ => None,
        }
    }

    pub fn store(&mut self, a: &Value, v: Value, width: u8) {
        match a {
            None | Some(V::VMethod(..)) => {}
            Some(a) => {
                let v = match v {
                    Some(V::Int(v)) => Some(V::Int(cut(v, width))),
                    v => v,
                };
                self.mem.insert(a.clone(), (v, width));
            }
        }
    }

    pub fn new_heap(&mut self) -> V {
        self.heap_n = self.heap_n.wrapping_add(1);
        V::ptr(Base::Heap(self.heap_n))
    }

    // ---- strings ----

    pub fn put_string(&mut self, s: &str) -> Value {
        let a = self.arena;
        if a >= ARENA_END {
            self.spent = true;
            return None;
        }
        let len = s.chars().count() as u32;
        for (k, ch) in s.chars().map(|c| c as u32 as u8).chain([0]).enumerate() {
            self.store(&Some(V::Int(a + k as u32)), Some(V::Int(u32::from(ch))), 1);
        }
        self.arena += (len + 16) & !7;
        Some(V::Int(a))
    }

    pub fn cstr(&self, v: &Value) -> Option<String> {
        match v.as_ref()? {
            V::Str(t) => t.s.clone(),
            V::Int(v) => {
                let v = *v;
                if !((ARENA..self.arena).contains(&v) || self.img.mapped(v) && !self.img.is_code(v)) {
                    return None;
                }
                let mut out = Vec::new();
                while out.len() < 512 {
                    match self.load(&Some(V::Int(v.wrapping_add(out.len() as u32))), 1) {
                        Some(V::Int(c)) if c != 0 => out.push(c as u8),
                        _ => break,
                    }
                }
                if !out.iter().all(|&c| (32..127).contains(&c) || c == 9) {
                    return None;
                }
                Some(out.into_iter().map(char::from).collect())
            }
            _ => None,
        }
    }

    /// The text a string object holds (its char* is at +4)
    pub fn strobj(&self, obj: &Value) -> Option<String> {
        let at = obj.as_ref()?.at(4);
        self.cstr(&self.load(&at, 4))
    }

    /// A string argument as text: a char* or a string object
    fn resolve(&self, v: &Value) -> Option<String> {
        if let Some(V::Str(t)) = v {
            return t.s.clone();
        }
        match self.cstr(v) {
            Some(s) if !s.is_empty() => Some(s),
            _ => self.strobj(v),
        }
    }

    fn store_obj(&mut self, obj: &V, p: Value) {
        for off in [0, 4] {
            self.store(&obj.at(off), p.clone(), 4);
        }
    }

    /// The text of a lookup `(*strtab->vtbl[2])(out, key)`: the key, written where the answer goes
    pub fn put_key(&mut self, out: &Value, key: &str) {
        let p = self.put_string(&format!("@{key}"));
        if let Some(out) = out {
            self.store_obj(out, p);
        }
    }

    // ---- callee argument bytes ----

    fn callee_pops(&mut self, target: u32) -> u32 {
        if let Some(&n) = self.argcount.get(&target) {
            return n;
        }
        let mut pops = 0;
        let mut a = target;
        for _ in 0..4000 {
            if !self.burn(1) {
                break;
            }
            let Ok(i) = self.img.decode(a) else { break };
            if i.op == "ret" {
                pops = i.imm(0).unwrap_or(0) as u32;
                break;
            }
            if i.op == "jmp" {
                if let Some(t) = i.rel() {
                    a = t; // a tail jump: the callee's ret is there
                    continue;
                }
            }
            a = i.next();
        }
        self.argcount.insert(target, pops);
        pops
    }

    fn args(&mut self, esp: &Value, n: usize) -> Vec<Value> {
        let n = n.min(MOST_ARGS);
        if !self.burn(n as u64) {
            return Vec::new();
        }
        (0..n).map(|k| self.load(&esp.as_ref().and_then(|e| e.at(4 * k as i64)), 4)).collect()
    }

    // ---- events: the Python's `Sink` ----

    fn push_call(&mut self, pc: u32, t: u32, ecx: Value, args: Vec<Value>) {
        if !self.burn(args.len() as u64 * 8 + 8) {
            return;
        }
        let rs: Vec<Option<String>> = args.iter().map(|a| self.resolve(a)).collect();
        if self.desc_ctors.contains(&t) {
            if let Some(Some(V::Int(d))) = args.first() {
                let snap = self.snap_descriptor(*d);
                self.desc_snaps.insert(self.events.len(), snap);
            }
        }
        let file = (t == self.file_find).then(|| self.strobj(args.first().unwrap_or(&None)));
        self.events.push(Event::Call { pc, t, ecx, args, rs });
        if let Some(file) = file {
            self.last_file = file;
        }
    }

    fn snap_descriptor(&mut self, d: u32) -> Snap {
        let raw: Vec<Value> = (0..24u32).map(|k| self.load(&Some(V::Int(d.wrapping_add(4 * k))), 4)).collect();
        let txt = raw
            .iter()
            .map(|v| {
                let c = self.cstr(v);
                let o = if c.is_none() { self.strobj(v) } else { None };
                (c, o)
            })
            .collect();
        Snap { raw, txt }
    }

    fn push_vcall(&mut self, pc: u32, target: Value, ecx: Value, args: Vec<Value>, strtab_slot: i64) {
        if !self.burn(args.len() as u64 * 8 + 8) {
            return;
        }
        // string-table lookups are answered as they happen: stack memory is reused later
        let lookup = matches!(&target, Some(V::VMethod(obj, slot)) if matches!(**obj, V::Ptr(Base::Strtab, _)) && *slot == strtab_slot) && args.len() >= 2;
        let answer = lookup.then(|| {
            let (a0, a1) = (self.strobj(&args[0]), self.strobj(&args[1]));
            let is = |t: &Option<String>| t.as_deref().is_some_and(super::anchors::is_key);
            match (a0, a1) {
                (a0, a1) if is(&a0) && !is(&a1) => a0.map(|k| (k, args[1].clone())),
                (a0, a1) if is(&a1) && !is(&a0) => a1.map(|k| (k, args[0].clone())),
                _ => None,
            }
        });
        self.events.push(Event::VCall { pc, target, ecx, args });
        if let Some(Some((key, out))) = answer {
            self.put_key(&out, &key);
        }
    }

    // ---- the hooks ----

    fn hook(&mut self, hook: Hook, ecx: &Value, a: &[Value]) -> Value {
        let a0 = a.first().cloned().flatten();
        let a1 = a.get(1).cloned().flatten();
        match hook {
            Hook::New => Some(self.new_heap()),
            Hook::Assign => {
                if let Some(obj) = ecx {
                    let mut p = a0;
                    // what Python takes as true: anything but nothing and 0
                    let given = !matches!(p, None | Some(V::Int(0)));
                    let s = if given { self.cstr(&p) } else { Some(String::new()) };
                    if let Some(s) = s {
                        if !matches!(p, Some(V::Int(v)) if (ARENA..self.arena).contains(&v)) {
                            p = self.put_string(&s);
                        }
                    }
                    self.store_obj(obj, p);
                }
                ecx.clone()
            }
            Hook::Copy => {
                if let (Some(obj), Some(src)) = (ecx, &a0) {
                    let p = self.load(&src.at(4), 4);
                    self.store_obj(obj, p);
                }
                ecx.clone()
            }
            Hook::Find => {
                let name = self.strobj(&a0);
                if let Some(obj) = ecx {
                    let name = name.filter(|n| !n.is_empty()).unwrap_or_else(|| "?".to_string());
                    let p = self.put_string(&format!("FILE:{name}"));
                    for off in (0..0xC).step_by(4) {
                        self.store(&obj.at(off), p.clone(), 4);
                    }
                }
                Some(V::Int(1))
            }
            Hook::Font => Some(V::str(self.strobj(&a0), Kind::Font)),
            Hook::Strtab => Some(V::ptr(Base::Strtab)),
            Hook::Colors => Some(V::ptr(Base::Colors)),
            Hook::Surface => {
                if self.centred {
                    // the surface is an object whose size reads as 0, so the centring offsets
                    // come out 0 and every position is the offset from the background
                    let p = V::ptr(Base::Surface(self.surface_names.len() as u32));
                    self.surface_names.insert(p.clone(), self.last_file.clone());
                    for off in crate::menus_make::spec::SURFACE_SIZE_FIELDS {
                        self.store(&p.at(off), Some(V::Int(0)), 4);
                    }
                    return Some(p);
                }
                Some(V::str(self.last_file.clone(), Kind::Surface))
            }
            Hook::Replay => Some(V::Int(0)),
            Hook::ColourStore => {
                // the colour lands in the pixel word: kept as the key, two bytes wide
                let v = if matches!(a0, Some(V::Str(_))) { a0 } else { self.load(&a0, 4) };
                if matches!(&v, Some(V::Str(t)) if t.kind == Kind::Colour) && a1.is_some() {
                    self.store(&a1, v, 2);
                }
                None
            }
        }
    }

    // ---- the walk ----

    pub fn run(&mut self, entry: u32, this: Value, args: &[Value], max_steps: u32, regs: Option<[Value; 8]>, stack_top: u32) {
        let mut r: [Value; 8] = regs.unwrap_or_default();
        let mut esp = stack_top;
        r[usize::from(ECX)] = this;
        // arguments as pushed by a caller, then the return address
        for v in args.iter().rev() {
            esp = esp.wrapping_sub(4);
            self.store(&Some(V::Int(esp)), v.clone(), 4);
        }
        esp = esp.wrapping_sub(4);
        self.store(&Some(V::Int(esp)), Some(V::Int(0xDEAD_BEEF)), 4);
        r[usize::from(ESP)] = Some(V::Int(esp));
        let mut w = Walk { r, flags: Flags::Unknown, carry: None, last_call_esp: Some(V::Int(esp)) };
        let mut pc = entry;
        for _ in 0..max_steps {
            if !self.burn(1) {
                return;
            }
            let Ok(i) = self.img.decode(pc) else {
                self.events.push(Event::Stop);
                return;
            };
            match self.step(&mut w, &i) {
                Some(next) => pc = next,
                None => return,
            }
        }
        self.events.push(Event::Stop);
    }

    fn val(&self, o: Opd, r: &[Value; 8]) -> Value {
        match o {
            Opd::Imm(v) => Some(V::Int(v as u32)),
            Opd::Reg(n, width) => {
                if width == 1 && n >= 4 {
                    // ah, ch, dh, bh: the second byte of eax..ebx
                    return r[usize::from(n - 4)].as_ref().and_then(V::int).map(|v| V::Int((v >> 8) & 0xFF));
                }
                let v = r[usize::from(n)].clone();
                match v {
                    Some(V::Int(x)) => Some(V::Int(cut(x, width))),
                    v => v,
                }
            }
            Opd::Mem { width, .. } => self.load(&self.addr(o, r), width),
            _ => None,
        }
    }

    fn put(&mut self, o: Opd, v: Value, r: &mut [Value; 8]) {
        let int = v.as_ref().and_then(V::int);
        match o {
            Opd::Reg(n, 1) if n >= 4 => {
                let k = usize::from(n - 4);
                r[k] = match (r[k].as_ref().and_then(V::int), int) {
                    (Some(old), Some(v)) => Some(V::Int((old & !0xFF00) | ((v & 0xFF) << 8))),
                    _ => None,
                };
            }
            Opd::Reg(n, width) => {
                let k = usize::from(n);
                if width == 4 {
                    r[k] = v;
                    return;
                }
                let m = if width == 1 { 0xFF } else { 0xFFFF };
                r[k] = match (r[k].as_ref().and_then(V::int), int) {
                    (Some(old), Some(v)) => Some(V::Int((old & !m) | (v & m))),
                    // the upper bits cannot be told; byte and word reads only see the low part
                    (None, Some(v)) => Some(V::Int(v & m)),
                    _ => None,
                };
            }
            Opd::Mem { width, .. } => {
                let a = self.addr(o, r);
                self.store(&a, v, width);
            }
            _ => {}
        }
    }

    /// One instruction; None ends the walk of this function
    fn step(&mut self, w: &mut Walk, i: &Insn) -> Option<u32> {
        const SP: usize = ESP as usize;
        let op = i.op;
        let (o0, o1) = (i.at(0), i.at(1));
        let pc = i.addr;
        let mut next = i.next();
        match op {
            "mov" => {
                let v = self.val(o1, &w.r);
                self.put(o0, v, &mut w.r);
            }
            "movzx" | "movsx" => {
                let mut v = self.val(o1, &w.r);
                if op == "movsx" {
                    if let Some(V::Int(x)) = v {
                        let width = match o1 {
                            Opd::Mem { width, .. } | Opd::Reg(_, width) => width,
                            _ => 4,
                        };
                        let bits = 8 * u32::from(width);
                        if bits < 32 && x & (1 << (bits - 1)) != 0 {
                            v = Some(V::Int(x.wrapping_sub(1 << bits)));
                        }
                    }
                }
                self.put(o0, v, &mut w.r);
            }
            "lea" => {
                let a = self.addr(o1, &w.r);
                self.put(o0, a, &mut w.r);
            }
            "push" => {
                let v = self.val(o0, &w.r);
                w.r[SP] = w.r[SP].as_ref().and_then(|e| e.at(-4));
                let at = w.r[SP].clone();
                self.store(&at, v, 4);
            }
            "pop" => {
                let v = self.load(&w.r[SP], 4);
                w.r[SP] = w.r[SP].as_ref().and_then(|e| e.at(4));
                self.put(o0, v, &mut w.r);
            }
            "add" | "sub" | "and" | "or" | "xor" | "adc" | "sbb" => {
                let (a, b) = (self.val(o0, &w.r), self.val(o1, &w.r));
                let same = o0 == o1;
                let (ai, bi) = (a.as_ref().and_then(V::int), b.as_ref().and_then(V::int));
                let res: Value = if (op == "xor" || op == "sub") && same {
                    Some(V::Int(0))
                } else if op == "sbb" && same && w.carry.is_some() {
                    // `neg r; sbb r, r`: all ones when the value negated was not 0
                    Some(V::Int(if w.carry == Some(true) { MASK } else { 0 }))
                } else if op == "or" && bi == Some(MASK) && matches!(o0, Opd::Reg(..)) {
                    Some(V::Int(MASK))
                } else if op == "and" && bi == Some(0) {
                    Some(V::Int(0))
                } else if let (Some(a), Some(b)) = (ai, bi) {
                    match op {
                        "add" => Some(a.wrapping_add(b)),
                        "sub" => Some(a.wrapping_sub(b)),
                        "and" => Some(a & b),
                        "or" => Some(a | b),
                        "xor" => Some(a ^ b),
                        _ => None,
                    }
                    .map(V::Int)
                } else if let (Some(p @ V::Ptr(..)), Some(b), "add" | "sub") = (&a, bi, op) {
                    p.at(if op == "add" { i64::from(b) } else { -signed(b) })
                } else {
                    None
                };
                self.put(o0, res.clone(), &mut w.r);
                w.flags = Flags::Result(res);
                w.carry = None;
            }
            "cmp" => {
                w.flags = Flags::Compare(self.val(o0, &w.r), self.val(o1, &w.r));
                w.carry = None;
            }
            "test" => {
                let (a, b) = (self.val(o0, &w.r), self.val(o1, &w.r));
                w.flags = match (&a, &b) {
                    (Some(V::Int(a)), Some(V::Int(b))) => Flags::Result(Some(V::Int(a & b))),
                    // a pointer or object the walk made: not null
                    _ if o0 == o1 && a.as_ref().is_some_and(|a| a.int().is_none()) => Flags::Result(Some(V::Int(1))),
                    _ => Flags::Unknown,
                };
            }
            "inc" | "dec" => {
                let d: i64 = if op == "inc" { 1 } else { -1 };
                let res = self.val(o0, &w.r).and_then(|a| a.at(d));
                self.put(o0, res.clone(), &mut w.r);
                w.flags = Flags::Result(res);
            }
            "neg" | "not" => {
                let a = self.val(o0, &w.r).and_then(|a| a.int());
                let res = a.map(|a| V::Int(if op == "neg" { a.wrapping_neg() } else { !a }));
                self.put(o0, res, &mut w.r);
                if op == "neg" {
                    w.carry = a.map(|a| a != 0);
                }
            }
            "shl" | "sal" | "shr" | "sar" => {
                let a = self.val(o0, &w.r).and_then(|a| a.int());
                let b = self.val(o1, &w.r).and_then(|b| b.int());
                let res = a.zip(b).map(|(a, b)| {
                    let b = b & 31;
                    V::Int(match op {
                        "shr" => a >> b,
                        "sar" => ((a as i32) >> b) as u32,
                        _ => a << b,
                    })
                });
                self.put(o0, res.clone(), &mut w.r);
                w.flags = Flags::Result(res);
            }
            "imul" | "imul3" => {
                let (a, b) = if op == "imul3" {
                    (self.val(o1, &w.r).and_then(|a| a.int()), i.imm(2).map(|b| b as u32))
                } else {
                    (self.val(o0, &w.r).and_then(|a| a.int()), self.val(o1, &w.r).and_then(|b| b.int()))
                };
                let res = a.zip(b).map(|(a, b)| V::Int(a.wrapping_mul(b)));
                self.put(o0, res, &mut w.r);
            }
            "cdq" => {
                w.r[usize::from(EDX)] = w.r[usize::from(EAX)].as_ref().and_then(V::int).map(|a| V::Int(if a & 0x8000_0000 != 0 { MASK } else { 0 }));
            }
            "stosd" | "stosb" | "movsd" | "movsb" => self.string_op(w, i),
            "repne_scasb" => self.string_length(w),
            "setcc" | "xchg" | "other" | "fpu" => {
                if matches!(o0, Opd::Reg(..)) {
                    self.put(o0, None, &mut w.r);
                }
                if op == "xchg" {
                    w.r[usize::from(EAX)] = None;
                }
            }
            "nop" | "int3" => {}
            "leave" => {
                w.r[SP] = w.r[usize::from(EBP)].clone();
                w.r[usize::from(EBP)] = self.load(&w.r[SP], 4);
                w.r[SP] = match w.r[SP] {
                    Some(V::Int(e)) => Some(V::Int(e.wrapping_add(4))),
                    _ => None,
                };
            }
            "loop" => {}
            "jmp" => {
                if let Some(t) = i.rel() {
                    if self.hooks.contains_key(&t) {
                        self.call(t, pc, &mut w.r);
                        return None;
                    }
                    next = t;
                } else {
                    // a switch's jump table (`jmp [reg*4 + table]`) whose index is known
                    let t = if matches!(o0, Opd::Mem { .. }) { self.val(o0, &w.r) } else { None };
                    match t {
                        Some(V::Int(t)) if self.img.is_code(t) => next = t,
                        _ => {
                            self.events.push(Event::Stop);
                            return None;
                        }
                    }
                }
            }
            "jmpf" => self.put(o0, None, &mut w.r),
            _ if op.starts_with('j') => {
                // cannot be told, or not taken: fall through
                if condition(op, &w.flags) == Some(true) {
                    if let Some(t) = i.rel() {
                        next = t;
                    }
                }
            }
            "call" => {
                if let Some(t) = i.rel() {
                    self.call(t, pc, &mut w.r);
                    w.last_call_esp = w.r[SP].clone();
                    w.flags = Flags::Unknown;
                }
            }
            "calli" => self.virtual_call(w, i),
            "ret" => return None,
            _ => {
                if matches!(o0, Opd::Reg(..)) {
                    self.put(o0, None, &mut w.r);
                }
            }
        }
        Some(next)
    }

    fn string_op(&mut self, w: &mut Walk, i: &Insn) {
        let width: u8 = if i.op.ends_with('d') { 4 } else { 1 };
        let step = i64::from(width);
        let count = if i.rep { w.r[usize::from(ECX)].as_ref().and_then(V::int) } else { Some(1) };
        let count = count.filter(|&n| n < 0x10000).filter(|&n| self.burn(u64::from(n)));
        if i.op.starts_with("stos") {
            let mut d = w.r[usize::from(EDI)].clone();
            match count {
                Some(n) if d.is_some() => {
                    for _ in 0..n {
                        let v = w.r[usize::from(EAX)].clone();
                        let v = if width == 4 { v } else { v.and_then(|v| v.int()).map(|v| V::Int(v & 0xFF)) };
                        self.store(&d, v, width);
                        d = d.and_then(|d| d.at(step));
                    }
                    w.r[usize::from(EDI)] = d;
                }
                _ => w.r[usize::from(EDI)] = None,
            }
        } else {
            let (mut s, mut d) = (w.r[usize::from(ESI)].clone(), w.r[usize::from(EDI)].clone());
            match count {
                Some(n) if s.is_some() && d.is_some() => {
                    for _ in 0..n {
                        let v = self.load(&s, width);
                        // a text stored byte by byte is copied byte by byte
                        if width == 4 && (v.is_none() || s.as_ref().and_then(|s| self.mem.get(s)).is_some_and(|m| m.1 == 1)) {
                            for q in 0..4 {
                                let b = self.load(&s.as_ref().and_then(|s| s.at(q)), 1);
                                self.store(&d.as_ref().and_then(|d| d.at(q)), b, 1);
                            }
                        } else {
                            self.store(&d, v, width);
                        }
                        s = s.and_then(|s| s.at(step));
                        d = d.and_then(|d| d.at(step));
                    }
                    w.r[usize::from(ESI)] = s;
                    w.r[usize::from(EDI)] = d;
                }
                _ => {
                    w.r[usize::from(ESI)] = None;
                    w.r[usize::from(EDI)] = None;
                }
            }
        }
        if i.rep {
            w.r[usize::from(ECX)] = Some(V::Int(0));
        }
    }

    /// `repne scasb`, a string's length: find the 0 from edi (al is 0), ecx counting down
    fn string_length(&mut self, w: &mut Walk) {
        let mut d = w.r[usize::from(EDI)].clone();
        let mut n = 0u32;
        while n < 4096 && d.is_some() && !matches!(self.load(&d, 1), None | Some(V::Int(0))) && self.burn(1) {
            d = d.and_then(|d| d.at(1));
            n += 1;
        }
        let ended = matches!(self.load(&d, 1), Some(V::Int(0)));
        let left = w.r[usize::from(ECX)].as_ref().and_then(V::int).filter(|_| ended);
        w.r[usize::from(ECX)] = left.map(|c| V::Int(c.wrapping_sub(n + 1)));
        w.r[usize::from(EDI)] = d.filter(|_| left.is_some()).and_then(|d| d.at(1));
    }

    fn virtual_call(&mut self, w: &mut Walk, i: &Insn) {
        const SP: usize = ESP as usize;
        let target = self.val(i.at(0), &w.r);
        let known = match &target {
            Some(V::VMethod(obj, slot)) => match **obj {
                V::Ptr(base, _) => self.vmethods.get(&(base, *slot)).copied(),
                _ => None,
            },
            _ => None,
        };
        let n = match (known, &target) {
            (Some(Method::Colour), _) => 1,
            (Some(Method::Pops(n)), _) => n,
            // an object whose real vtable its constructor stored: the method's own `ret N`
            (None, Some(V::Int(t))) if self.img.is_code(*t) && self.real_vtables => (self.callee_pops(*t) / 4) as usize,
            // a method the walk cannot name: it pops what was pushed since the last call
            _ => match (&w.r[SP], &w.last_call_esp) {
                (Some(V::Int(now)), Some(V::Int(last))) => ((i64::from(*last) - i64::from(*now)).max(0) / 4) as usize,
                _ => 0,
            },
        };
        let n = n.min(MOST_ARGS);
        let args = self.args(&w.r[SP], n);
        let ecx = w.r[usize::from(ECX)].clone();
        let first = args.first().cloned().flatten();
        self.push_vcall(i.addr, target, ecx, args, crate::menus_make::spec::STRTAB_SLOT);
        w.r[SP] = w.r[SP].as_ref().and_then(|e| e.at(4 * n as i64));
        w.r[usize::from(EAX)] = match known {
            Some(Method::Colour) => Some(V::str(self.strobj(&first), Kind::Colour)),
            _ => None,
        };
        w.r[usize::from(ECX)] = None;
        w.r[usize::from(EDX)] = None;
        w.last_call_esp = w.r[SP].clone();
        w.flags = Flags::Unknown;
    }

    fn call(&mut self, t: u32, pc: u32, r: &mut [Value; 8]) {
        const SP: usize = ESP as usize;
        let c = usize::from(ECX);
        if let Some(&hook) = self.hooks.get(&t) {
            let args = self.args(&r[SP], hook.args());
            let ecx = r[c].clone();
            let ret = self.hook(hook, &ecx, &args);
            self.push_call(pc, t, ecx, args);
            let pops = self.callee_pops(t);
            r[SP] = r[SP].as_ref().and_then(|e| e.at(i64::from(pops)));
            r[usize::from(EAX)] = ret;
            r[c] = None;
            r[usize::from(EDX)] = None;
            return;
        }
        let pops = self.callee_pops(t);
        let n = (pops / 4) as usize;
        let ecx = r[c].clone();
        let into = self.depth < self.max_depth && self.inline.as_mut().is_some_and(|x| x.takes(t, &ecx));
        if into {
            let args = self.args(&r[SP], n);
            if !self.burn(args.len() as u64 + 8) {
                return;
            }
            self.events.push(Event::Enter { t, ecx: ecx.clone(), args: args.clone() });
            let mut sub: [Value; 8] = Default::default();
            for k in [EBX, EBP, ESI, EDI] {
                sub[usize::from(k)] = r[usize::from(k)].clone();
            }
            // the callee's stack sits below the caller's
            let top = r[SP].as_ref().and_then(V::int).unwrap_or(STACK_TOP).wrapping_sub(0x40);
            self.depth += 1;
            self.run(t, ecx.clone(), &args, MOST_STEPS, Some(sub), top);
            self.depth -= 1;
            r[SP] = r[SP].as_ref().and_then(|e| e.at(i64::from(pops)));
            r[usize::from(EAX)] = if self.returns_this.contains(&t) { ecx } else { None };
            r[c] = None;
            r[usize::from(EDX)] = None;
            self.events.push(Event::Leave { t });
            return;
        }
        let args = self.args(&r[SP], n);
        self.push_call(pc, t, ecx.clone(), args);
        r[SP] = r[SP].as_ref().and_then(|e| e.at(i64::from(pops)));
        r[usize::from(EAX)] = if self.ctors.contains(&t) { ecx } else { None };
        r[c] = None;
        r[usize::from(EDX)] = None;
    }
}

struct Walk {
    r: [Value; 8],
    flags: Flags,
    /// The carry a `neg` left, for an `sbb r, r` after it
    carry: Option<bool>,
    last_call_esp: Value,
}

enum Flags {
    Unknown,
    Result(Value),
    Compare(Value, Value),
}

fn cut(v: u32, width: u8) -> u32 {
    match width {
        1 => v & 0xFF,
        2 => v & 0xFFFF,
        _ => v,
    }
}

fn condition(op: &str, flags: &Flags) -> Option<bool> {
    let (a, b) = match flags {
        Flags::Unknown => return None,
        Flags::Result(r) => {
            let r = match r {
                Some(V::Int(r)) => *r,
                // a pointer: non-zero
                Some(_) if op == "je" || op == "jne" => return Some(op == "jne"),
                _ => return None,
            };
            let (z, s) = (r == 0, r & 0x8000_0000 != 0);
            return match op {
                "je" => Some(z),
                "jne" => Some(!z),
                "js" => Some(s),
                "jns" => Some(!s),
                "jle" => Some(z || s),
                "jg" => Some(!z && !s),
                "jl" => Some(s),
                "jge" => Some(!s),
                _ => None,
            };
        }
        Flags::Compare(a, b) => (a, b),
    };
    let (x, y) = match (a, b) {
        (Some(V::Ptr(p, i)), Some(V::Ptr(q, j))) if p == q => (*i as u32, *j as u32),
        (Some(V::Int(x)), Some(V::Int(y))) => (*x, *y),
        (Some(a), Some(V::Int(0))) if (op == "je" || op == "jne") && a.int().is_none() => return Some(op == "jne"),
        _ => return None,
    };
    let (sx, sy) = (x as i32, y as i32);
    match op {
        "je" => Some(x == y),
        "jne" => Some(x != y),
        "jb" => Some(x < y),
        "jae" => Some(x >= y),
        "jbe" => Some(x <= y),
        "ja" => Some(x > y),
        "jl" => Some(sx < sy),
        "jge" => Some(sx >= sy),
        "jle" => Some(sx <= sy),
        "jg" => Some(sx > sy),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menus_make::image::{Image, Section};

    /// The walk over a few bytes of code at a fake address
    fn walk(code: &[u8], regs: &[(u8, u32)]) -> Vec<Value> {
        let mut buf = code.to_vec();
        buf.push(0xC3);
        buf.extend([0x90; 16]);
        let img = Image { data: &buf, sections: vec![Section { name: ".text".into(), va: 0x1000, vsize: buf.len() as u32, raw: 0, rsize: buf.len() }] };
        let mut e = Emu::new(&img, 1000);
        let mut r: [Value; 8] = Default::default();
        for &(k, v) in regs {
            r[usize::from(k)] = Some(V::Int(v));
        }
        let mut w = Walk { r, flags: Flags::Unknown, carry: None, last_call_esp: None };
        let mut pc = 0x1000;
        while let Some(next) = e.step(&mut w, &img.decode(pc).unwrap()) {
            pc = next;
        }
        w.r.to_vec()
    }

    #[test]
    fn high_byte_registers_are_the_second_byte() {
        // or bh, 1; and bh, 0xfe; inc edi: bh is ebx's second byte, edi stays its own
        let r = walk(b"\x80\xcf\x01\x80\xe7\xfe\x47", &[(3, 0x80), (7, 1)]);
        assert_eq!((r[3].clone(), r[7].clone()), (Some(V::Int(0x80)), Some(V::Int(2))));
        // mov ah, 0x12; mov al, ah
        let r = walk(b"\xb4\x12\x88\xe0", &[(0, 0)]);
        assert_eq!(r[0], Some(V::Int(0x1212)));
    }

    #[test]
    fn a_string_length_scan_is_carried_out() {
        // "ab" stored at edi; or ecx, -1; xor eax, eax; repne scasb
        let text = b"\xc6\x07\x61\xc6\x47\x01\x62\xc6\x47\x02\x00";
        let scan = b"\x83\xc9\xff\x33\xc0\xf2\xae";
        let r = walk(&[&text[..], scan].concat(), &[(7, 0x5000)]);
        assert_eq!((r[1].clone(), r[7].clone()), (Some(V::Int(!3)), Some(V::Int(0x5003))));
        // a text the walk cannot tell: neither is known afterwards
        let r = walk(scan, &[(7, 0x6000)]);
        assert_eq!((r[1].clone(), r[7].clone()), (None, None));
    }

    #[test]
    fn a_dword_copy_carries_a_text_stored_byte_by_byte() {
        // "abc" stored at esi a byte at a time; movsd; the four bytes back into eax ebx edx
        let text = b"\xc6\x06\x61\xc6\x46\x01\x62\xc6\x46\x02\x63\xc6\x46\x03\x00";
        let back = b"\x0f\xb6\x47\xfc\x0f\xb6\x5f\xfd\x0f\xb6\x57\xfe";
        // movsd; mov ecx, 1; rep movsd
        for copy in [&b"\xa5"[..], b"\xb9\x01\x00\x00\x00\xf3\xa5"] {
            let r = walk(&[&text[..], copy, back].concat(), &[(1, 1), (6, 0x5000), (7, 0x6000)]);
            assert_eq!((r[0].clone(), r[3].clone(), r[2].clone()), (Some(V::Int(0x61)), Some(V::Int(0x62)), Some(V::Int(0x63))), "{copy:?}");
        }
        // a dword stored whole is still copied whole: mov dword [esi], 0x11223344; movsd; mov eax, [edi-4]
        let r = walk(b"\xc7\x06\x44\x33\x22\x11\xa5\x8b\x47\xfc", &[(6, 0x5000), (7, 0x6000)]);
        assert_eq!(r[0], Some(V::Int(0x1122_3344)));
    }

    #[test]
    fn a_file_search_writes_only_its_small_object() {
        let code = [0xC3u8; 16];
        let img = Image { data: &code, sections: vec![Section { name: ".text".into(), va: 0x1000, vsize: 16, raw: 0, rsize: 16 }] };
        let mut e = Emu::new(&img, 1000);
        let obj = Some(V::Int(0x5000));
        e.hook(Hook::Find, &obj, &[None]);
        let written: Vec<bool> = (0..6).map(|k| e.mem.contains_key(&V::Int(0x5000 + 4 * k))).collect();
        assert_eq!(written, [true, true, true, false, false, false]);
    }

    #[test]
    fn a_walk_that_loops_for_ever_ends_at_its_limit() {
        let code = [0xEB, 0xFE]; // jmp itself
        let img = Image { data: &code, sections: vec![Section { name: ".text".into(), va: 0x1000, vsize: 2, raw: 0, rsize: 2 }] };
        let mut e = Emu::new(&img, 50);
        e.run(0x1000, None, &[], MOST_STEPS, None, STACK_TOP);
        assert!(e.spent);
    }
}
