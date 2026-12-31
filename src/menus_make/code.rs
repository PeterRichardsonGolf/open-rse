//! What the extractor reads from the code without walking it: a function's body, the classes and
//! builders a screen reaches, and the constructor calls counted in a function (the `--check`).

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use super::config::Config;
use super::image::Image;
use super::x86::{Insn, Opd};

const MOST_BODY: usize = 20_000;
/// The most instructions read for this in one extraction
const MOST_READ: u64 = 60_000_000;

pub struct Code<'c, 'i, 'a, 'v> {
    pub img: &'i Image<'a>,
    pub cfg: &'c Config<'v>,
    builders: HashMap<u32, Vec<u32>>,
    bodies: HashMap<u32, std::rc::Rc<Vec<Insn>>>,
    read: u64,
    /// The limit was reached: what was counted is not to be used
    pub spent: bool,
}

impl<'c, 'i, 'a, 'v> Code<'c, 'i, 'a, 'v> {
    pub fn new(img: &'i Image<'a>, cfg: &'c Config<'v>) -> Self {
        Code { img, cfg, builders: HashMap::new(), bodies: HashMap::new(), read: 0, spent: false }
    }

    /// One function: a linear sweep to the ret past its furthest forward branch
    pub fn body(&mut self, f: u32) -> std::rc::Rc<Vec<Insn>> {
        if let Some(b) = self.bodies.get(&f) {
            // going over it again counts too
            self.read += b.len() as u64 / 16 + 1;
            self.spent |= self.read >= MOST_READ;
            return b.clone();
        }
        let mut body = Vec::new();
        let (mut a, mut last) = (f, f);
        for _ in 0..MOST_BODY {
            if self.read >= MOST_READ {
                self.spent = true;
                break;
            }
            self.read += 1;
            let Ok(i) = self.img.decode(a) else { break };
            body.push(i);
            if i.op.starts_with('j') {
                if let Some(t) = i.rel() {
                    last = last.max(t);
                }
            }
            if i.op == "ret" && i.next() > last {
                break;
            }
            a = i.next();
        }
        let body = std::rc::Rc::new(body);
        self.bodies.insert(f, body.clone());
        body
    }

    fn direct_callees(&mut self, f: u32) -> Vec<u32> {
        self.body(f).iter().filter(|i| i.op == "call").filter_map(Insn::rel).collect()
    }

    /// The span of the widget library's constructors and methods: its own parts belong to the
    /// widgets the file already describes
    pub fn widget_library(&self) -> (u32, u32) {
        let known = || self.cfg.ctors.keys().chain(self.cfg.methods.keys()).copied().chain([self.cfg.api("CONTAINER")]);
        let lo = known().min().unwrap_or(0) & !0xFFFF;
        let hi = (known().max().unwrap_or(0) | 0xFFFF).saturating_add(1);
        (lo, hi)
    }

    /// The functions a composite widget's constructor calls (and those they call) that make
    /// widgets: walked on the composite object like a screen's build functions
    pub fn composite_builders(&mut self, ctor: u32) -> Vec<u32> {
        if let Some(b) = self.builders.get(&ctor) {
            return b.clone();
        }
        let api = ["CONTAINER", "OP_NEW", "STR_ASSIGN", "STR_ASSIGN2", "STR_COPY", "STR_COPY2", "FILE_FIND", "FONT_GET", "STRTAB", "COLORS", "SURFACE_LOAD"];
        let known: HashSet<u32> = self.cfg.ctors.keys().chain(self.cfg.methods.keys()).copied().chain(api.iter().map(|n| self.cfg.api(n))).collect();
        let mut out = Vec::new();
        let mut frontier = VecDeque::from([(ctor, 0)]);
        let mut seen = HashSet::from([ctor]);
        while let Some((f, d)) = frontier.pop_front() {
            for c in self.direct_callees(f) {
                if seen.contains(&c) || known.contains(&c) || !self.img.is_code(c) {
                    continue;
                }
                seen.insert(c);
                if !self.count_ctor_calls(c, &[]).is_empty() {
                    out.push(c);
                }
                if d + 1 < 2 {
                    frontier.push_back((c, d + 1));
                }
            }
        }
        self.builders.insert(ctor, out.clone());
        out
    }

    fn is_class(&self, f: u32) -> bool {
        let base = [self.cfg.api("CONTAINER"), self.cfg.api("WIDGET_BASE")];
        let mut a = f;
        for _ in 0..60 {
            let Ok(i) = self.img.decode(a) else { return false };
            if i.op == "call" && i.rel().is_some_and(|t| base.contains(&t)) {
                return true;
            }
            if i.op == "ret" {
                return false;
            }
            a = i.next();
        }
        false
    }

    /// Constructors of widget classes reached from a screen's functions, three calls deep; `own`
    /// (its constructor) is left out
    pub fn widget_classes(&mut self, roots: &[u32], own: u32) -> Vec<u32> {
        let (lo, hi) = self.widget_library();
        let (mut seen, mut found) = (HashSet::new(), BTreeSet::new());
        let mut stack: Vec<(u32, u32)> = roots.iter().map(|&r| (r, 0)).collect();
        while let Some((f, d)) = stack.pop() {
            if seen.contains(&f) || (lo..hi).contains(&f) {
                continue;
            }
            seen.insert(f);
            if f != own && self.is_class(f) {
                found.insert(f);
                continue;
            }
            if d < 3 {
                for c in own_callees(&self.body(f)) {
                    if self.img.is_code(c) {
                        stack.push((c, d + 1));
                    }
                }
            }
        }
        found.into_iter().collect()
    }

    /// Functions on a call path from a screen's functions to the constructor of a composite, the
    /// roots left out: walked on the screen object so the composite is made
    pub fn composite_leads(&mut self, roots: &[u32], targets: &HashSet<u32>) -> HashSet<u32> {
        let (lo, hi) = self.widget_library();
        let mut leads = HashSet::new();
        if targets.is_empty() {
            return leads;
        }
        fn go(code: &mut Code, f: u32, targets: &HashSet<u32>, lib: (u32, u32), path: &mut Vec<u32>, leads: &mut HashSet<u32>) {
            if targets.contains(&f) {
                leads.extend(path.iter().copied());
                return;
            }
            if path.len() >= 3 || (lib.0..lib.1).contains(&f) {
                return;
            }
            let mut seen = HashSet::new();
            for c in code.direct_callees(f) {
                if code.spent {
                    return;
                }
                if code.img.is_code(c) && !path.contains(&c) && seen.insert(c) {
                    path.push(c);
                    go(code, c, targets, lib, path, leads);
                    path.pop();
                }
            }
        }
        for &r in roots {
            go(self, r, targets, (lo, hi), &mut Vec::new(), &mut leads);
        }
        for r in roots {
            leads.remove(r);
        }
        leads.retain(|f| !targets.contains(f));
        leads
    }

    /// Widgets a function creates, counted from its code without running it: a constructor call
    /// outside a loop once, one inside a counted loop once per pass. In order of first meeting
    pub fn count_ctor_calls(&mut self, f: u32, once: &[&str]) -> Vec<(&'static str, i64)> {
        let body = self.body(f);
        let mut loops: Vec<(u32, u32, i64)> = Vec::new();
        for (k, i) in body.iter().enumerate() {
            let Some(top) = i.rel() else { continue };
            if !(i.op.starts_with('j') && i.op != "jmp" && top < i.addr && k > 0) {
                continue;
            }
            // the compare, with only moves (which leave the flags) between it and the branch
            let mut compare = None;
            for back in 1..4 {
                if back > k {
                    break;
                }
                let j = &body[k - back];
                if j.op == "cmp" {
                    compare = Some(j);
                    break;
                }
                if !matches!(j.op, "mov" | "lea" | "push" | "pop") {
                    break;
                }
            }
            let Some(c) = compare else { continue };
            let (Opd::Reg(reg, _), Opd::Imm(end)) = (c.at(0), c.at(1)) else { continue };
            let whole = Opd::Reg(reg, 4);
            let (mut step, mut init) = (None, None);
            for j in body.iter() {
                if (top..i.addr).contains(&j.addr) && j.at(0) == whole {
                    if j.op == "add" {
                        if let Some(v) = j.imm(1) {
                            step = Some(v);
                        }
                    }
                    if j.op == "inc" {
                        step = Some(1);
                    }
                }
            }
            for j in body.iter() {
                if j.addr < top && j.at(0) == whole {
                    if j.op == "mov" {
                        if let Some(v) = j.imm(1) {
                            init = Some(v);
                        }
                    }
                    if j.op == "xor" && j.at(1) == j.at(0) {
                        init = Some(0);
                    }
                }
            }
            if let (Some(step), Some(init)) = (step.filter(|&s| s != 0), init) {
                if end > init {
                    let span = end.saturating_sub(init);
                    let trips = if matches!(i.op, "jle" | "jbe") {
                        span.div_euclid(step) + 1
                    } else {
                        -(-span).div_euclid(step)
                    };
                    loops.push((top, i.addr, trips));
                }
            }
        }
        let mut n: Vec<(&'static str, i64)> = Vec::new();
        for i in body.iter().filter(|i| i.op == "call") {
            let Some(&role) = i.rel().and_then(|t| self.cfg.ctors.get(&t)) else { continue };
            let kind = match role {
                "button_desc" => "button",
                "label_desc" => "label",
                k => k,
            };
            let read = loops.iter().filter(|(top, bottom, _)| !once.contains(&kind) && (*top..=*bottom).contains(&i.addr));
            let trips = read.fold(1i64, |n, l| n.saturating_mul(l.2));
            match n.iter_mut().find(|(k, _)| *k == kind) {
                Some(e) => e.1 = e.1.saturating_add(trips),
                None => n.push((kind, trips)),
            }
        }
        n
    }
}

/// The functions a body calls. A thunk (its first branch is a jump, straight after a `pop`) ends at
/// that jump: the sweep would go on into the functions that only happen to follow it
fn own_callees(body: &[Insn]) -> Vec<u32> {
    let branch = body.iter().position(|i| i.op == "ret" || i.op.starts_with('j'));
    let tail = branch.filter(|&k| k > 0 && body[k].op == "jmp" && body[k - 1].op == "pop").and_then(|k| body[k].rel().map(|t| (k, t)));
    let body = tail.map_or(body, |(k, _)| &body[..k]);
    body.iter().filter(|i| i.op == "call").filter_map(Insn::rel).chain(tail.map(|(_, t)| t)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swept(code: &[u8]) -> Vec<Insn> {
        let mut buf = code.to_vec();
        buf.extend([0x90; 16]);
        let mut a = 0;
        let mut body = Vec::new();
        while a < code.len() {
            let i = super::super::x86::decode(&buf[a..], 0x1000 + a as u32).unwrap();
            a += i.size as usize;
            body.push(i);
        }
        body
    }

    #[test]
    fn a_thunk_ends_at_its_tail_jump() {
        // push esi; mov esi, ecx; call 0x1100; mov ecx, esi; pop esi; jmp 0x5000; then another
        // function: call 0x1200; ret
        let thunk = b"\x56\x8b\xf1\xe8\xf8\x00\x00\x00\x8b\xce\x5e\xe9\xf0\x3f\x00\x00\xe8\xeb\x01\x00\x00\xc3";
        assert_eq!(own_callees(&swept(thunk)), [0x1100, 0x5000]);
        // a jump with no pop before it goes to a loop's test: the sweep goes on
        assert_eq!(own_callees(&swept(b"\xeb\x00\xe8\xf9\x01\x00\x00\xc3")), [0x1200]);
    }
}
