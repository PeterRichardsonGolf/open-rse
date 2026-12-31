//! tools/menus/anchors.py, one to one: what the extractor needs, found in any build of the engine
//! by the recipes of tools/menus/recipes.py (read here as the Python wrote them).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::index::Index;
use super::sha1;
use super::x86::Opd;

pub const RECIPES: &str = include_str!("../../tools/menus/recipes.py");
pub const ROGUE_SPEAR_RECIPES: &str = include_str!("../../tools/menus/recipes_rogue_spear.py");

/// The window round a function its local callees lie in, and the most callers one has
const LOCAL_WINDOW: u32 = 0x10000;
const LOCAL_CALLERS: usize = 6;
/// How far before a table's entry a load of the table may point
const TABLE_REACH: u32 = 0x40;

/// A literal of the recipe file: a text, a number or a tuple of these
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Text(String),
    Num(i64),
    Tuple(Vec<Lit>),
}

impl Lit {
    fn text(&self) -> &str {
        match self {
            Lit::Text(t) => t,
            _ => "",
        }
    }

    fn num(&self) -> i64 {
        match self {
            Lit::Num(n) => *n,
            _ => 0,
        }
    }
}

/// The recipes, `(key, recipe)` in resolution order
pub fn recipes(file: &str) -> Vec<(String, Vec<Lit>)> {
    let text = file.split_once("RECIPES = ").map_or("", |(_, t)| t);
    let mut chars = text.chars().peekable();
    let list = literal(&mut chars);
    let Some(Lit::Tuple(list)) = list else { return Vec::new() };
    list.into_iter()
        .filter_map(|pair| match pair {
            Lit::Tuple(p) => match p.as_slice() {
                [Lit::Text(k), Lit::Tuple(r)] => Some((k.clone(), r.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

fn skip(c: &mut Chars) {
    while c.peek().is_some_and(|x| x.is_whitespace() || *x == ',') {
        c.next();
    }
}

fn literal(c: &mut Chars) -> Option<Lit> {
    skip(c);
    match *c.peek()? {
        open @ ('[' | '(') => {
            c.next();
            let close = if open == '[' { ']' } else { ')' };
            let mut items = Vec::new();
            loop {
                skip(c);
                if *c.peek()? == close {
                    c.next();
                    return Some(Lit::Tuple(items));
                }
                items.push(literal(c)?);
            }
        }
        '\'' | '"' => {
            let mut text = String::new();
            // adjacent literals are one text
            while let Some(&q @ ('\'' | '"')) = c.peek() {
                c.next();
                loop {
                    match c.next()? {
                        x if x == q => break,
                        '\\' => text.push(c.next()?),
                        x => text.push(x),
                    }
                }
                while c.peek().is_some_and(|x| x.is_whitespace()) {
                    c.next();
                }
            }
            Some(Lit::Text(text))
        }
        _ => {
            let mut n = String::new();
            while c.peek().is_some_and(|x| x.is_ascii_digit() || *x == '-') {
                n.push(c.next()?);
            }
            n.parse().ok().map(Lit::Num)
        }
    }
}

/// A text as Python's `%r` writes it
pub fn python_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

struct Resolver<'x, 'i, 'a> {
    ix: &'x Index<'i, 'a>,
    values: HashMap<String, u32>,
    why: HashMap<String, String>,
    fp: std::cell::OnceCell<HashMap<String, Vec<u32>>>,
    deep: HashMap<u32, String>,
    consts: std::cell::OnceCell<BTreeMap<u32, BTreeSet<u32>>>,
    library: HashSet<u32>,
}

type Found = Result<u32, String>;

impl<'x, 'i, 'a> Resolver<'x, 'i, 'a> {
    fn new(ix: &'x Index<'i, 'a>) -> Self {
        Resolver { ix, values: HashMap::new(), why: HashMap::new(), fp: Default::default(), deep: HashMap::new(), consts: Default::default(), library: HashSet::new() }
    }


    fn fp_map(&self, fp: &str) -> &[u32] {
        let map = self.fp.get_or_init(|| {
            let mut map: HashMap<String, Vec<u32>> = HashMap::new();
            for &f in &self.ix.starts {
                map.entry(self.ix.fingerprint(f)).or_default().push(f);
            }
            map
        });
        map.get(fp).map_or(&[], Vec::as_slice)
    }

    /// The last virtual table a function stores into its object
    fn vtable_of(&self, f: u32) -> Option<u32> {
        let img = self.ix.img;
        let mut last = None;
        for i in self.ix.body(f) {
            if i.op != "mov" {
                continue;
            }
            if let (Opd::Mem { base: Some(_), disp: 0, .. }, Opd::Imm(v)) = (i.at(0), i.at(1)) {
                let Ok(v) = u32::try_from(v) else { continue };
                if img.mapped(v) && !img.is_code(v) && img.u32(v).is_some_and(|x| x != 0 && img.is_code(x)) {
                    last = Some(v);
                }
            }
        }
        last
    }

    fn vt_entries(&self, vt: u32) -> Vec<u32> {
        let img = self.ix.img;
        (0..64u32).map_while(|k| img.u32(vt.wrapping_add(4 * k)).filter(|&v| v != 0 && img.is_code(v))).collect()
    }

    fn deep(&mut self, f: u32) -> String {
        if let Some(d) = self.deep.get(&f) {
            return d.clone();
        }
        let ix = self.ix;
        let mut h = ix.fingerprint(f);
        // a function calls few distinct others, however often
        let mut memo: HashMap<u32, String> = HashMap::new();
        for t in ix.calls_of(f).filter(|t| (ix.tv..ix.tend).contains(t)) {
            h.push_str(memo.entry(t).or_insert_with(|| ix.fingerprint(t)));
        }
        if let Some(vt) = self.vtable_of(f) {
            for e in self.vt_entries(vt) {
                h.push_str(&ix.fingerprint(e));
            }
        }
        let d = sha1::short(h.as_bytes());
        self.deep.insert(f, d.clone());
        d
    }

    /// The distinct callees of a function in code order that sit near it and have few callers
    fn local_callees(&self, f: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for t in self.ix.calls_of(f) {
            if t == f || !seen.insert(t) {
                continue;
            }
            if t.abs_diff(f) < LOCAL_WINDOW && self.ix.callers_of(t).len() <= LOCAL_CALLERS && !self.library.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// The functions that load a constant in [p - reach, p]
    fn table_users(&self, p: u32) -> Vec<u32> {
        let consts = self.consts.get_or_init(|| self.ix.constants());
        consts.range(p.saturating_sub(TABLE_REACH)..=p).flat_map(|(_, fs)| fs.iter().copied()).collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// Among functions with the same code, the accessor whose result is used to look up RSC_
    /// keys (kind "RSC_") or other keys (kind "KEY")
    fn singleton(&self, fp: &str, kind: &str) -> Found {
        let ix = self.ix;
        let cands = self.fp_map(fp).to_vec();
        let at: HashMap<u32, usize> = cands.iter().enumerate().map(|(k, &c)| (c, k)).collect();
        let mut score: Vec<(u32, u32)> = cands.iter().map(|&c| (c, 0)).collect();
        for (_, body) in ix.functions() {
            for (k, i) in body.iter().enumerate() {
                let Some(&c) = i.rel().filter(|_| i.op == "call").and_then(|t| at.get(&t)) else { continue };
                for j in body.iter().skip(k + 1).take(7) {
                    let Some(v) = j.imm(0).filter(|_| j.op == "push") else { continue };
                    let t = u32::try_from(v).ok().and_then(|v| ix.string_at.get(&v));
                    if let Some(t) = t.filter(|t| is_key(t)) {
                        if t.starts_with("RSC_") == (kind == "RSC_") {
                            score[c].1 += 1;
                        }
                        break;
                    }
                }
            }
        }
        score.sort_by(|a, b| b.1.cmp(&a.1));
        match score.as_slice() {
            [first, second, ..] if first.1 > 0 && first.1 >= 3 * second.1.max(1) => Ok(first.0),
            _ => {
                let shown: Vec<String> = score.iter().take(3).map(|(a, n)| format!("({a}, {n})")).collect();
                Err(format!("no accessor stands out ([{}])", shown.join(", ")))
            }
        }
    }

    fn one(&mut self, recipe: &[Lit]) -> Found {
        let kind = recipe.first().map_or("", Lit::text);
        let arg = |k: usize| recipe.get(k).cloned().unwrap_or(Lit::Num(0));
        let ix = self.ix;
        match kind {
            "fp" => {
                let mut cands = self.fp_map(arg(1).text()).to_vec();
                let deep = arg(2);
                if cands.len() > 1 && !deep.text().is_empty() {
                    cands.retain(|&c| self.deep(c) == deep.text());
                }
                return match cands.as_slice() {
                    [c] => Ok(*c),
                    _ => Err(format!("{} functions match", cands.len())),
                };
            }
            "fpnear" => {
                let mut cands = self.fp_map(arg(1).text()).to_vec();
                let next = arg(2);
                let Some(&near) = self.values.get(next.text()) else { return Err(format!("needs {}", next.text())) };
                cands.sort_by_key(|c| c.abs_diff(near));
                return match cands.as_slice() {
                    [a, b, ..] if u64::from(a.abs_diff(near)) * 4 < u64::from(b.abs_diff(near)) => Ok(*a),
                    _ => Err(format!("{} functions match, none clearly next to {}", cands.len(), next.text())),
                };
            }
            "fpuse" => return self.singleton(arg(1).text(), arg(2).text()),
            "uses" => {
                let text = arg(1);
                return match ix.funcs_using(text.text()).as_slice() {
                    [f] => Ok(*f),
                    fs => {
                        let why = if ix.unique(text.text()).is_none() { "not unique in the image".to_string() } else { format!("{} functions use it", fs.len()) };
                        Err(format!("literal {}: {why}", python_repr(text.text())))
                    }
                };
            }
            "tableuse" => {
                let text = arg(1);
                let ptrs = ix.unique(text.text()).map(|va| ix.data_pointers(va)).unwrap_or_default();
                let [p] = ptrs.as_slice() else { return Err(format!("literal {}: {} table entries", python_repr(text.text()), ptrs.len())) };
                return match self.table_users(*p).as_slice() {
                    [f] => Ok(*f),
                    fs => Err(format!("literal {}: {} functions load its table", python_repr(text.text()), fs.len())),
                };
            }
            "secbase" => {
                let name = arg(1);
                return ix.img.sections.iter().find(|s| s.name == name.text()).map(|s| s.va).ok_or_else(|| format!("no section {}", name.text()));
            }
            _ => {}
        }
        let key = arg(1);
        let Some(&base) = self.values.get(key.text()) else { return Err(format!("needs {}", key.text())) };
        let k = usize::try_from(arg(2).num()).unwrap_or(usize::MAX);
        match kind {
            "caller" => match ix.callers_of(base).as_slice() {
                [c] => Ok(*c),
                cs => Err(format!("{} callers", cs.len())),
            },
            "seq" => {
                let q = self.local_callees(base);
                q.get(k).copied().ok_or_else(|| format!("only {} local callees", q.len()))
            }
            "callee" => {
                let mut seen = HashSet::new();
                let q: Vec<u32> = ix.calls_of(base).filter(|&t| seen.insert(t)).collect();
                q.get(k).copied().ok_or_else(|| format!("only {} callees", q.len()))
            }
            "vt" => {
                let es = self.vtable_of(base).map(|vt| self.vt_entries(vt)).unwrap_or_default();
                es.get(k).copied().ok_or_else(|| format!("class has {} virtual functions", es.len()))
            }
            "initend" => {
                let mut a = base;
                for _ in 0..super::MOST_INITS {
                    a = a.checked_add(4).ok_or("the initialisers do not end")?;
                    if !ix.img.is_code(ix.img.u32(a).unwrap_or(0)) {
                        return Ok(a);
                    }
                }
                Err("the initialisers do not end".to_string())
            }
            "same" => Ok(base),
            "rel" => {
                let fp = arg(3);
                if recipe.len() > 3 && ix.fingerprint(base) != fp.text() {
                    return Err("the function differs from the one the offset was taken in".to_string());
                }
                Ok((i64::from(base) + arg(2).num()) as u32)
            }
            "dref" => {
                let d = ix.data_refs(base);
                let delta = if recipe.len() > 3 { arg(3).num() } else { 0 };
                d.get(k).map(|&a| (i64::from(a) + delta) as u32).ok_or_else(|| format!("only {} data references", d.len()))
            }
            _ => Err(format!("unknown recipe {}", python_repr(kind))),
        }
    }

    fn run<'r>(&mut self, recipes: impl Iterator<Item = &'r (String, Vec<Lit>)>) {
        for (key, recipe) in recipes {
            match self.one(recipe) {
                Ok(v) => {
                    self.values.insert(key.clone(), v);
                }
                Err(why) => {
                    self.values.remove(key);
                    self.why.insert(key.clone(), why);
                }
            }
        }
    }
}

/// Whether a text is shaped like a string-table key (two or more of A-Z, 0-9, _, the first a letter)
pub fn is_key(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() >= 2 && b[0].is_ascii_uppercase() && b[1..].iter().all(|&c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_')
}

/// Key -> address, and why each missing one was not found
pub fn resolve(ix: &Index, file: &str) -> (HashMap<String, u32>, HashMap<String, String>) {
    let recipes = recipes(file);
    let mut r = Resolver::new(ix);
    // the library first (its recipes are the fingerprints), so local callees can leave it out
    let lib = |k: &str| ["api.", "ctor.", "method."].iter().any(|p| k.starts_with(p));
    r.run(recipes.iter().filter(|(k, _)| lib(k)));
    r.library = r.values.values().copied().collect();
    r.run(recipes.iter().filter(|(k, _)| !lib(k)));
    (r.values, r.why)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recipe_file_reads_whole() {
        let r = recipes(RECIPES);
        assert_eq!(r[0].0, "api.OP_NEW");
        assert_eq!(r[0].1[0], Lit::Text("fp".into()));
        assert_eq!(r.len(), RECIPES.matches("('fp', ").count() + RECIPES.matches("('same', ").count() + r.iter().filter(|(_, x)| !["fp", "same"].contains(&x[0].text())).count());
        assert_eq!(r.last().unwrap().0, "campaign.build.5");
    }

    #[test]
    fn a_text_is_quoted_as_python_quotes_it() {
        assert_eq!(python_repr("MMW_QUIT"), "'MMW_QUIT'");
        assert_eq!(python_repr("it's"), "\"it's\"");
    }

    #[test]
    fn the_end_of_the_initialisers_is_found_in_a_bounded_walk() {
        // code from address 0, zeros for data: what is read is 0, which lies in that code
        let data: &'static [u8] = Box::leak(vec![0u8; 0x2000].into_boxed_slice());
        let section = |name: &str, va, raw| crate::menus_make::image::Section { name: name.to_string(), va, vsize: 0x1000, raw, rsize: 0x1000 };
        let img: &'static crate::menus_make::image::Image = Box::leak(Box::new(crate::menus_make::image::Image { data, sections: vec![section(".text", 0, 0), section(".data", 0x2000, 0x1000)] }));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let ix = crate::menus_make::index::Index::new(img).unwrap();
            let mut r = Resolver::new(&ix);
            r.values.insert("b".to_string(), 0x2000);
            let _ = tx.send(r.one(&[Lit::Text("initend".into()), Lit::Text("b".into())]));
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(20)).expect("it did not end"), Ok(0x2004));
        assert!(!img.is_code(0), "address 0 is never code");
    }
}
