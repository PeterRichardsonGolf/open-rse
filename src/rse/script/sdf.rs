#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enum {
    pub name: String,
    pub variants: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub name: String,
    pub parent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueType {
    Bool,
    Int,
    Float,
    String,
    Group,
    Enum(String),
    Tag(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DefaultValue {
    Bool(bool),
    Int(i32),
    Float(f32),
    String(String),
    Enum(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub name: String,
    pub value_type: ValueType,
    pub default: Option<DefaultValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub name: String,
    pub return_type: Option<ValueType>,
    pub parameters: Vec<Parameter>,
    pub description: Option<String>,
}

#[derive(Debug, Default)]
pub struct Schema {
    pub enums: Vec<Enum>,
    pub tags: Vec<Tag>,
    /// Each routine list retains its declaration order.
    pub events: Vec<Signature>,
    pub responses: Vec<Signature>,
    pub queries: Vec<Signature>,
}

impl Schema {
    pub(super) fn accepts(&self, expected: &ValueType, actual: &ValueType) -> bool {
        if expected == actual {
            return true;
        }
        let ValueType::Tag(child) = actual else {
            return false;
        };
        let mut child = child.as_str();
        for _ in &self.tags {
            let Some(parent) = self
                .tags
                .iter()
                .find(|tag| tag.name == child)
                .and_then(|tag| tag.parent.as_ref())
            else {
                break;
            };
            if matches!(expected, ValueType::Tag(name) if name == parent) {
                return true;
            }
            child = parent;
        }
        false
    }

    fn value_type(&self, name: String) -> Option<ValueType> {
        Some(match name.as_str() {
            "bool" => ValueType::Bool,
            "int" => ValueType::Int,
            "float" => ValueType::Float,
            "string" => ValueType::String,
            "Group" => ValueType::Group,
            _ if self.enums.iter().any(|entry| entry.name == name) => ValueType::Enum(name),
            _ if self.tags.iter().any(|entry| entry.name == name) => ValueType::Tag(name),
            _ => return None,
        })
    }

    fn default_value(&self, value_type: &ValueType, token: Token<'_>) -> Option<DefaultValue> {
        use DefaultValue as D;
        use ValueType as T;
        Some(match (value_type, token) {
            (T::Bool, Token::Word(word)) => D::Bool(word.parse().ok()?),
            (T::Int, Token::Word(word)) => D::Int(word.parse().ok()?),
            (T::Float, Token::Word(word)) => D::Float(word.parse().ok()?),
            (T::String, Token::Quoted(text)) => D::String(unquote(text)),
            (T::Enum(name), Token::Quoted(text)) => {
                let text = unquote(text);
                let entry = self.enums.iter().find(|entry| &entry.name == name)?;
                D::Enum(entry.variants.iter().position(|variant| *variant == text)?)
            }
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'a> {
    Word(&'a str),
    Quoted(&'a str),
    Punctuation(char),
}

fn unquote(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && matches!(chars.peek(), Some('"' | '\\')) {
            result.extend(chars.next());
        } else {
            result.push(ch);
        }
    }
    result
}

struct Parser<'a> {
    tokens: std::iter::Peekable<std::vec::IntoIter<(usize, Token<'a>)>>,
    line: usize,
}

fn tokenize(text: &str) -> Result<Parser<'_>, String> {
    let mut tokens = Vec::new();
    let mut line = 1;
    let mut chars = text.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        match ch {
            '\n' => line += 1,
            ch if ch.is_whitespace() || ch == '\u{feff}' => {}
            '/' if chars.next_if(|&(_, next)| next == '/').is_some() => {
                while chars.next_if(|&(_, next)| next != '\n').is_some() {}
            }
            '/' if chars.next_if(|&(_, next)| next == '*').is_some() => loop {
                match chars.next() {
                    Some((_, '*')) if chars.next_if(|&(_, next)| next == '/').is_some() => break,
                    Some((_, '\n')) => line += 1,
                    Some(_) => {}
                    None => return Err(format!("line {line}: unclosed comment")),
                }
            },
            '"' => {
                let start_line = line;
                let end = loop {
                    match chars.next() {
                        Some((end, '"')) => break end,
                        Some((_, '\\')) => {
                            chars.next_if(|&(_, next)| next == '"' || next == '\\');
                        }
                        Some((_, '\n')) => line += 1,
                        Some(_) => {}
                        None => return Err(format!("line {start_line}: unclosed string")),
                    }
                };
                tokens.push((start_line, Token::Quoted(&text[start + ch.len_utf8()..end])));
            }
            '{' | '}' | '(' | ')' | ':' | ';' | ',' | '=' => {
                tokens.push((line, Token::Punctuation(ch)));
            }
            ch if word_char(ch) => {
                while chars.next_if(|&(_, next)| word_char(next)).is_some() {}
                let end = chars.peek().map_or(text.len(), |&(index, _)| index);
                tokens.push((line, Token::Word(&text[start..end])));
            }
            _ => return Err(format!("line {line}: unexpected character {ch:?}")),
        }
    }
    Ok(Parser {
        tokens: tokens.into_iter().peekable(),
        line,
    })
}

fn word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '_' | '+' | '-' | '.')
}

impl Parser<'_> {
    fn error(&self, message: impl std::fmt::Display) -> String {
        format!("line {}: {message}", self.line)
    }

    fn next(&mut self) -> Option<Token<'_>> {
        self.tokens.next().map(|(line, token)| {
            self.line = line;
            token
        })
    }

    fn consume(&mut self, punctuation: char) -> bool {
        self.tokens
            .next_if(|&(_, token)| token == Token::Punctuation(punctuation))
            .is_some()
    }

    fn expect(&mut self, punctuation: char) -> Result<(), String> {
        if self.consume(punctuation) {
            Ok(())
        } else {
            Err(self.error(format!("expected {punctuation:?}")))
        }
    }

    fn name(&mut self) -> Result<String, String> {
        if let Some(Token::Word(word)) = self.next() {
            if word.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
                && word
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            {
                return Ok(word.into());
            }
        }
        Err(self.error("expected identifier"))
    }

    fn quoted(&mut self) -> Result<String, String> {
        if let Some(Token::Quoted(text)) = self.next() {
            Ok(unquote(text))
        } else {
            Err(self.error("expected quoted string"))
        }
    }

    fn value_type(&mut self, schema: &Schema) -> Result<ValueType, String> {
        let name = self.name()?;
        schema
            .value_type(name.clone())
            .ok_or_else(|| self.error(format!("unknown type {name}")))
    }

    fn signature(
        &mut self,
        schema: &Schema,
        return_type: Option<ValueType>,
    ) -> Result<Signature, String> {
        let name = self.name()?;
        self.expect('(')?;
        let mut parameters = Vec::new();
        if !self.consume(')') {
            loop {
                let value_type = self.value_type(schema)?;
                let parameter = self.name()?;
                let default = if self.consume('=') {
                    let value = self
                        .next()
                        .and_then(|token| schema.default_value(&value_type, token));
                    Some(value.ok_or_else(|| {
                        self.error(format!("invalid default for {name}.{parameter}"))
                    })?)
                } else {
                    None
                };
                parameters.push(Parameter {
                    name: parameter,
                    value_type,
                    default,
                });
                if self.consume(')') {
                    break;
                }
                self.expect(',')?;
            }
        }
        let description = if matches!(self.tokens.peek(), Some((_, Token::Quoted(_)))) {
            Some(self.quoted()?)
        } else {
            None
        };
        Ok(Signature {
            name,
            return_type,
            parameters,
            description,
        })
    }
}

/// Read a scripting definition file. Enum members and routine overloads keep their file order.
pub fn parse(text: &str) -> Result<Schema, String> {
    let mut schema = Schema::default();
    let mut parser = tokenize(text)?;
    while parser.tokens.peek().is_some() {
        match parser.name()?.as_str() {
            "enum" => {
                let name = parser.name()?;
                parser.expect('{')?;
                let mut variants = vec![parser.quoted()?];
                while parser.consume(',') {
                    variants.push(parser.quoted()?);
                }
                parser.expect('}')?;
                schema.enums.push(Enum { name, variants });
            }
            "tag" => {
                let name = parser.name()?;
                let parent = if parser.consume(':') {
                    Some(parser.name()?)
                } else {
                    None
                };
                schema.tags.push(Tag { name, parent });
            }
            "event" => schema.events.push(parser.signature(&schema, None)?),
            "void" => schema.responses.push(parser.signature(&schema, None)?),
            "query" => {
                let result = parser.value_type(&schema)?;
                schema
                    .queries
                    .push(parser.signature(&schema, Some(result))?);
            }
            kind => return Err(parser.error(format!("unknown declaration {kind}"))),
        }
        parser.expect(';')?;
    }
    for tag in &schema.tags {
        if let Some(parent) = &tag.parent {
            if !schema.tags.iter().any(|entry| &entry.name == parent) {
                return Err(format!("unknown parent {parent} for tag {}", tag.name));
            }
        }
    }
    Ok(schema)
}
