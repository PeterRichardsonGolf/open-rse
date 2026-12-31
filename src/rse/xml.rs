/// An element in an engine data file, with the original tag and attribute spelling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(value.as_str()))
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children
            .iter()
            .find(|child| child.name.eq_ignore_ascii_case(name))
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> {
        self.children
            .iter()
            .filter(move |child| child.name.eq_ignore_ascii_case(name))
    }
}

/// Read a single root element. Text and attribute values accept standard XML references
/// as well as literal ampersands used in engine data.
pub fn parse(text: &str) -> Result<Element, String> {
    let mut input = text.trim_start_matches('\u{feff}');
    let mut stack: Vec<Element> = Vec::new();
    let mut root = None;

    while !input.is_empty() {
        if let Some(rest) = input.strip_prefix("<!--") {
            input = delimited(rest, "-->")?.1;
        } else if let Some(rest) = input.strip_prefix("<?") {
            input = delimited(rest, "?>")?.1;
        } else if let Some(rest) = input.strip_prefix("<![CDATA[") {
            let (content, next) = delimited(rest, "]]>")?;
            stack
                .last_mut()
                .ok_or("CDATA outside the root element")?
                .text
                .push_str(content);
            input = next;
        } else if let Some(rest) = input.strip_prefix('<') {
            input = rest.trim_start();
            let closed = if let Some(rest) = input.strip_prefix('/') {
                let mut rest = rest.trim_start();
                let name = take_name(&mut rest);
                input = rest
                    .trim_start()
                    .strip_prefix('>')
                    .ok_or("Unterminated closing tag")?;
                let element = stack.pop().ok_or("Unexpected closing tag")?;
                // Two shipped actor files close LOD3 with the previous LOD2 tag.
                let actor_lod = element.name.eq_ignore_ascii_case("LOD3")
                    && name.eq_ignore_ascii_case("LOD2")
                    && stack
                        .last()
                        .is_some_and(|parent| parent.name.eq_ignore_ascii_case("ActorFile"));
                if !element.name.eq_ignore_ascii_case(name) && !actor_lod {
                    return Err(format!("Expected </{}>, found </{name}>", element.name));
                }
                Some(element)
            } else {
                if stack.len() >= MAX_DEPTH {
                    return Err(format!("Elements nested more than {MAX_DEPTH} deep"));
                }
                let element = open_element(&mut input)?;
                let rest = input.trim_start();
                if let Some(next) = rest
                    .strip_prefix('/')
                    .and_then(|next| next.trim_start().strip_prefix('>'))
                {
                    input = next;
                    Some(element)
                } else {
                    input = rest.strip_prefix('>').ok_or("Unterminated opening tag")?;
                    stack.push(element);
                    None
                }
            };
            if let Some(mut element) = closed {
                element.text = element.text.trim().to_owned();
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(element);
                } else if root.replace(element).is_some() {
                    return Err("Multiple root elements".into());
                }
            }
        } else {
            let end = input.find('<').unwrap_or(input.len());
            let (content, next) = input.split_at(end);
            if let Some(element) = stack.last_mut() {
                element.text.push_str(&references(content));
            } else if !content.trim().is_empty() {
                return Err("Text outside the root element".into());
            }
            input = next;
        }
    }

    if let Some(element) = stack.last() {
        return Err(format!("Unclosed <{}>", element.name));
    }
    root.ok_or_else(|| "Missing root element".into())
}

/// The most elements that stand one inside another, the root counted
const MAX_DEPTH: usize = 64;

fn take_name<'a>(input: &mut &'a str) -> &'a str {
    let end = input
        .find(|c: char| c.is_whitespace() || "<>/=!?'\"".contains(c))
        .unwrap_or(input.len());
    let (name, rest) = input.split_at(end);
    *input = rest;
    name
}

fn delimited<'a>(input: &'a str, end: &str) -> Result<(&'a str, &'a str), String> {
    input
        .split_once(end)
        .ok_or_else(|| format!("Missing {end}"))
}

fn open_element(input: &mut &str) -> Result<Element, String> {
    let name = take_name(input);
    if name.is_empty() {
        return Err("Missing element name".into());
    }
    let mut attrs = Vec::new();
    loop {
        *input = input.trim_start();
        if input.is_empty() || input.starts_with(['/', '>']) {
            break;
        }
        let key = take_name(input);
        if key.is_empty() {
            return Err(format!("Invalid attribute in <{name}>"));
        }
        *input = input
            .trim_start()
            .strip_prefix('=')
            .ok_or_else(|| format!("Missing '=' after {key} in <{name}>"))?
            .trim_start();
        let value = if input.starts_with(['\'', '"']) {
            let (quote, value) = input.split_at(1);
            let (value, rest) = delimited(value, quote)?;
            *input = rest;
            value
        } else {
            let end = input
                .char_indices()
                .find_map(|(index, c)| {
                    let self_close = c == '/' && input[index + 1..].trim_start().starts_with('>');
                    (c.is_whitespace() || c == '>' || self_close).then_some(index)
                })
                .unwrap_or(input.len());
            let (value, rest) = input.split_at(end);
            *input = rest;
            value
        };
        attrs.push((key.to_owned(), references(value).into_owned()));
    }
    Ok(Element {
        name: name.to_owned(),
        attrs,
        text: String::new(),
        children: Vec::new(),
    })
}

fn references(input: &str) -> std::borrow::Cow<'_, str> {
    if !input.contains('&') {
        return input.into();
    }
    let mut result = String::new();
    let mut rest = input;
    while let Some((prefix, tail)) = rest.split_once('&') {
        result.push_str(prefix);
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .unwrap_or(tail.len());
        let (reference, suffix) = tail.split_at(end);
        let decoded = match reference {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            numeric => numeric
                .strip_prefix('#')
                .and_then(|digits| {
                    if let Some(hex) = digits.strip_prefix(['x', 'X']) {
                        u32::from_str_radix(hex, 16).ok()
                    } else {
                        digits.parse().ok()
                    }
                })
                .and_then(char::from_u32),
        };
        if let (Some(c), Some(next)) = (decoded, suffix.strip_prefix(';')) {
            result.push(c);
            rest = next;
        } else {
            result.push('&');
            rest = tail;
        }
    }
    result.push_str(rest);
    result.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_engine_spacing_and_preserves_spelling() {
        let root = parse("\u{feff}<?xml version='1.0'?>\r\n< Root key = Bare KEY='Value >' >\r\n<!-- comment --><Child />\n<child > Alpha &amp; Beta </ CHILD >\n</ root >").unwrap();
        assert_eq!(root.name, "Root");
        assert_eq!(
            root.attrs,
            [
                ("key".to_owned(), "Bare".to_owned()),
                ("KEY".to_owned(), "Value >".to_owned())
            ]
        );
        assert_eq!(root.attr("KeY"), Some("Bare"));
        assert_eq!(root.child("cHIlD").unwrap().name, "Child");
        assert_eq!(
            root.children_named("Child").last().unwrap().text,
            "Alpha & Beta"
        );
    }

    #[test]
    fn preserves_paths_literal_ampersands_and_cdata() {
        let root = parse(r"<root path=C:\data\mods/sub><name>A & B <![CDATA[<C>]]> &#x44;</name><empty a=b/></root>").unwrap();
        assert_eq!(root.attr("path"), Some(r"C:\data\mods/sub"));
        assert_eq!(root.child("name").unwrap().text, "A & B <C> D");
        assert_eq!(root.child("empty").unwrap().attr("a"), Some("b"));
    }

    #[test]
    fn reports_malformed_structure() {
        for source in ["", "<a><b></a>", "<a>", "<a/> <b/>", "<a value='x>"] {
            assert!(parse(source).is_err(), "{source}");
        }
    }

    #[test]
    fn accepts_actor_lod3_closed_as_lod2() {
        let root = parse("<ActorFile><LOD2>a.chr</LOD2><LOD3>b.chr</LOD2></ActorFile>").unwrap();
        assert_eq!(root.child("LOD3").unwrap().text, "b.chr");
    }

    #[test]
    fn shipped_pseudo_xml() {
        for_game_files(
            "pseudo-XML",
            |name| {
                name.ends_with(".gun")
                    || name.ends_with(".atr")
                    || name.ends_with(".off")
                    || matches!(name, "campaign.xml" | "cmbtmodl.xml")
            },
            |bytes| parse(std::str::from_utf8(bytes).map_err(|error| error.to_string())?).map(drop),
        );
    }

    #[test]
    fn elements_nested_too_deep_are_an_error() {
        let nested = |n: usize| "<a>".repeat(n) + &"</a>".repeat(n);
        assert!(parse(&nested(MAX_DEPTH)).is_ok());
        assert!(parse(&nested(MAX_DEPTH + 1)).is_err());
        // However deep a file goes, it is an error and no crash
        assert!(parse(&nested(1_000_000)).is_err());
        assert!(parse(&("<a>".repeat(MAX_DEPTH) + "<b/>" + &"</a>".repeat(MAX_DEPTH))).is_err());
    }
}

#[cfg(test)]
pub(super) fn for_game_files(
    label: &str,
    matches: impl Fn(&str) -> bool,
    mut read: impl FnMut(&[u8]) -> Result<(), String>,
) {
    use std::{fs, path::PathBuf};
    for (game, variable) in [("GR", "RR_RSE_GR_DATA"), ("SoAF", "RR_RSE_SOAF_DATA")] {
        let Some(root) = std::env::var_os(variable) else {
            println!("SKIPPED {label} {game}: set {variable}");
            continue;
        };
        let mut dirs = vec![PathBuf::from(root)];
        let mut count = 0;
        while let Some(dir) = dirs.pop() {
            for entry in
                fs::read_dir(&dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
            {
                let entry = entry.unwrap();
                let path = entry.path();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    dirs.push(path);
                } else if kind.is_file()
                    && matches(&entry.file_name().to_string_lossy().to_ascii_lowercase())
                {
                    let bytes = fs::read(&path)
                        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                    read(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                    count += 1;
                }
            }
        }
        if label != ".off" || game != "GR" {
            assert!(
                count > 0,
                "{label}: no {game} files found through {variable}"
            );
        }
        println!("{label} {game}: {count} files");
    }
}
