//! The part of TOML that `tools/menus_extract.py` writes: tables (`[a.b]`), arrays of tables
//! (`[[a.b.c]]`), `key = value` with strings, integers, booleans, arrays and inline tables, and
//! `#` comments. Keys may be bare words or digits (a flow table's `0 = "goto campaign"`).

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<Value>),
    Table(BTreeMap<String, Value>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Table(t) => t.get(key),
            _ => None,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            Value::Float(f) => Some(*f as i64),
            _ => None,
        }
    }

    pub fn bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn array(&self) -> &[Value] {
        match self {
            Value::Array(a) => a,
            _ => &[],
        }
    }

    pub fn table(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Table(t) => Some(t),
            _ => None,
        }
    }
}

/// The text with the comment cut off: a `#` outside a string
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

/// How many lists and tables the text opens and closes, those in strings not counted
fn brackets(text: &str) -> (usize, usize) {
    let (mut opened, mut closed) = (0, 0);
    let (mut quoted, mut escaped) = (false, false);
    for c in text.bytes() {
        match c {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'[' | b'{' if !quoted => opened += 1,
            b']' | b'}' if !quoted => closed += 1,
            _ => {}
        }
    }
    (opened, closed)
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.at < self.s.len() && (self.s[self.at] == b' ' || self.s[self.at] == b'\t') {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        self.space();
        if self.peek() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn key(&mut self) -> Result<String, String> {
        self.space();
        if self.peek() == Some(b'"') {
            return self.string();
        }
        let start = self.at;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' {
                self.at += 1;
            } else {
                break;
            }
        }
        if start == self.at {
            return Err(format!("a key is expected at column {}", start + 1));
        }
        Ok(String::from_utf8_lossy(&self.s[start..self.at]).into_owned())
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = Vec::new();
        loop {
            match self.peek() {
                None => return Err("a string is not closed".to_string()),
                Some(b'"') => {
                    self.at += 1;
                    return Ok(String::from_utf8_lossy(&out).into_owned());
                }
                Some(b'\\') => {
                    self.at += 1;
                    let c = self.peek().ok_or("a string ends in a backslash")?;
                    out.push(match c {
                        b'n' => b'\n',
                        b't' => b'\t',
                        other => other,
                    });
                    self.at += 1;
                }
                Some(c) => {
                    out.push(c);
                    self.at += 1;
                }
            }
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.space();
        match self.peek() {
            Some(b'"') => self.string().map(Value::Str),
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    if self.eat(b']') {
                        return Ok(Value::Array(items));
                    }
                    items.push(self.value()?);
                    if !self.eat(b',') {
                        if self.eat(b']') {
                            return Ok(Value::Array(items));
                        }
                        return Err("an array's items are separated by commas".to_string());
                    }
                }
            }
            Some(b'{') => {
                self.at += 1;
                let mut table = BTreeMap::new();
                loop {
                    if self.eat(b'}') {
                        return Ok(Value::Table(table));
                    }
                    let k = self.key()?;
                    if !self.eat(b'=') {
                        return Err(format!("{k} has no = in an inline table"));
                    }
                    table.insert(k, self.value()?);
                    if !self.eat(b',') {
                        if self.eat(b'}') {
                            return Ok(Value::Table(table));
                        }
                        return Err("an inline table's entries are separated by commas".to_string());
                    }
                }
            }
            _ => {
                let start = self.at;
                while let Some(c) = self.peek() {
                    if c.is_ascii_alphanumeric() || c == b'-' || c == b'+' || c == b'.' || c == b'_' {
                        self.at += 1;
                    } else {
                        break;
                    }
                }
                let word = std::str::from_utf8(&self.s[start..self.at]).unwrap_or("").replace('_', "");
                match word.as_str() {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    _ => {
                        if let Some(hex) = word.strip_prefix("0x") {
                            return i64::from_str_radix(hex, 16).map(Value::Int).map_err(|e| format!("{word}: {e}"));
                        }
                        word.parse::<i64>().map(Value::Int).or_else(|_| word.parse::<f64>().map(Value::Float)).map_err(|_| format!("{word:?} is not a value"))
                    }
                }
            }
        }
    }
}

/// The table at a dotted path, made if it is not there; an array of tables gives its last
fn table_at<'a>(root: &'a mut BTreeMap<String, Value>, path: &[String]) -> Result<&'a mut BTreeMap<String, Value>, String> {
    let mut t = root;
    for k in path {
        let entry = t.entry(k.clone()).or_insert_with(|| Value::Table(BTreeMap::new()));
        t = match entry {
            Value::Table(next) => next,
            Value::Array(items) => match items.last_mut() {
                Some(Value::Table(next)) => next,
                _ => return Err(format!("{k} is not a table")),
            },
            _ => return Err(format!("{k} is not a table")),
        };
    }
    Ok(t)
}

fn dotted(header: &str) -> Vec<String> {
    header.split('.').map(|k| k.trim().trim_matches('"').to_string()).collect()
}

/// Reads the text into one table
pub fn parse(text: &str) -> Result<Value, String> {
    let mut root = BTreeMap::new();
    let mut current: Vec<String> = Vec::new();
    // Multi-line arrays are joined until their brackets close
    let mut pending = String::new();
    for (n, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if pending.is_empty() && line.is_empty() {
            continue;
        }
        let ctx = |e: String| format!("line {}: {e}", n + 1);
        if pending.is_empty() {
            if let Some(h) = line.strip_prefix("[[").and_then(|l| l.strip_suffix("]]")) {
                let path = dotted(h);
                let (last, parent) = path.split_last().ok_or_else(|| ctx("an empty header".to_string()))?;
                let t = table_at(&mut root, parent).map_err(ctx)?;
                match t.entry(last.clone()).or_insert_with(|| Value::Array(Vec::new())) {
                    Value::Array(items) => items.push(Value::Table(BTreeMap::new())),
                    _ => return Err(ctx(format!("{last} is not an array of tables"))),
                }
                current = path;
                continue;
            }
            if let Some(h) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                current = dotted(h);
                table_at(&mut root, &current).map_err(ctx)?;
                continue;
            }
        }
        pending.push_str(line);
        pending.push(' ');
        let (opened, closed) = brackets(&pending);
        if opened > closed {
            continue;
        }
        let whole = std::mem::take(&mut pending);
        let mut p = Parser { s: whole.as_bytes(), at: 0 };
        let k = p.key().map_err(ctx)?;
        if !p.eat(b'=') {
            return Err(ctx(format!("{k} has no =")));
        }
        let v = p.value().map_err(ctx)?;
        table_at(&mut root, &current).map_err(ctx)?.insert(k, v);
    }
    if !pending.is_empty() {
        return Err("the text ends inside a list or a table".to_string());
    }
    Ok(Value::Table(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_extractor_writes() {
        let text = "# a comment\n[source]\ngrid = [640, 480]\n\n[screens.main_menu]\nshell_mode = 2\nmusic = { cd_track = 2, loop = true }\nflow = { 0 = \"goto campaign\", 7 = \"quit\" }\n\n[[screens.main_menu.widgets]]\nkind = \"bitmap\"\nid = -1\nbitmap = \"mm_bg00\" # the back\n\n[[screens.main_menu.widgets]]\nkind = \"button\"\ntext_key = \"MMW_QUIT\"\nslides = { short = [{ bitmap = \"credits_0\", ms = 10000 }] }\n";
        let v = parse(text).unwrap();
        assert_eq!(v.get("source").and_then(|s| s.get("grid")).map(|g| g.array().len()), Some(2));
        let mm = v.get("screens").and_then(|s| s.get("main_menu")).unwrap();
        assert_eq!(mm.get("shell_mode").and_then(Value::int), Some(2));
        assert_eq!(mm.get("music").and_then(|m| m.get("loop")).and_then(Value::bool), Some(true));
        assert_eq!(mm.get("flow").and_then(|f| f.get("7")).and_then(Value::str), Some("quit"));
        let ws = mm.get("widgets").unwrap().array();
        assert_eq!(ws.len(), 2);
        assert_eq!(ws[0].get("id").and_then(Value::int), Some(-1));
        assert_eq!(ws[0].get("bitmap").and_then(Value::str), Some("mm_bg00"));
        let slides = ws[1].get("slides").and_then(|s| s.get("short")).unwrap().array();
        assert_eq!(slides[0].get("ms").and_then(Value::int), Some(10000));
    }

    #[test]
    fn brackets_in_a_string_are_not_counted() {
        let v = parse("[source]\nbuild = \"Game[.exe\"\nother = \"a \\\" {[\"\n\n[splash]\nloading = \"x\"\n").unwrap();
        assert_eq!(v.get("source").and_then(|s| s.get("build")).and_then(Value::str), Some("Game[.exe"));
        assert_eq!(v.get("splash").and_then(|s| s.get("loading")).and_then(Value::str), Some("x"));
        let v = parse("a = [\n  \"]\",\n  \"}\",\n]\nb = 1\n").unwrap();
        assert_eq!((v.get("a").map(|a| a.array().len()), v.get("b").and_then(Value::int)), (Some(2), Some(1)));
    }

    #[test]
    fn a_file_that_ends_inside_a_list_or_table_is_an_error() {
        for cut in ["[source]\na = 1\nb = [1, 2", "a = { x = 1,", "a = [\n  \"one\",\n", "[splash"] {
            assert!(parse(cut).is_err(), "{cut:?}");
        }
    }

    #[test]
    fn a_hash_in_a_string_is_not_a_comment() {
        let v = parse("a = \"x # y\"\n").unwrap();
        assert_eq!(v.get("a").and_then(Value::str), Some("x # y"));
    }
}
