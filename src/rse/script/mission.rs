use super::sdf::{Schema, Signature, ValueType};
use std::collections::BTreeMap;
use std::mem::size_of;

#[derive(Debug)]
pub struct Script {
    pub fields: Vec<Field>,
    pub tags: Vec<Tag>,
    pub strings: BTreeMap<u32, Vec<u8>>,
    pub triggers: Vec<Trigger>,
    pub mismatches: Vec<String>,
}

#[derive(Debug)]
pub struct Field {
    pub id: u32,
    pub name: String,
    pub default: FieldDefault,
}

#[derive(Debug)]
pub enum FieldDefault {
    Int(i32),
    StringId(u32),
    Unknown { kind: u32, word: u32 },
}

#[derive(Debug)]
pub struct Tag {
    pub id: u32,
    pub tag_type: String,
    pub name: String,
    pub flags: u8,
}

#[derive(Debug)]
pub struct Trigger {
    pub group: Option<u32>,
    pub event: Call,
    pub responses: Vec<Call>,
    pub queries: BTreeMap<u32, Call>,
    pub comment: String,
}

impl Trigger {
    /// Guards are part of the ordered response list.
    pub fn conditions(&self) -> impl Iterator<Item = &Call> {
        self.responses
            .iter()
            .filter(|call| matches!(call.name.as_str(), "ContinueIf" | "StopIf" | "RedirectIf"))
    }

    fn calls(&self) -> impl Iterator<Item = &Call> {
        std::iter::once(&self.event)
            .chain(&self.responses)
            .chain(self.queries.values())
    }
}

#[derive(Debug)]
pub struct Call {
    pub offset: usize,
    pub ordinal: u32,
    pub name: String,
    pub arguments: Vec<Argument>,
    pub return_type: Option<ValueType>,
}

#[derive(Debug)]
pub struct Argument {
    pub value_type: ValueType,
    pub value: Value,
}

#[derive(Debug)]
pub enum Value {
    Bool(bool),
    Int(i32),
    Float(f32),
    StringId(u32),
    Group(u32),
    Tag(u32),
    Enum(u32),
    Field(u32),
    Query(u32),
    Unknown { mode: u32, word: u32 },
}

struct Reader<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize, context: &str) -> Result<&'a [u8], String> {
        let rest = &self.data[self.offset..];
        let bytes = rest
            .get(..len)
            .ok_or_else(|| format!("byte {}: truncated {context}", self.offset))?;
        self.offset += len;
        Ok(bytes)
    }

    fn word(&mut self, context: &str) -> Result<u32, String> {
        let bytes = self.bytes(size_of::<u32>(), context)?;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
    }

    fn text_bytes(&mut self, context: &str) -> Result<&'a [u8], String> {
        let len = self.word(context)? as usize;
        self.bytes(len, context)
    }

    fn text(&mut self, context: &str) -> Result<String, String> {
        Ok(String::from_utf8_lossy(self.text_bytes(context)?).into_owned())
    }

    fn call(&mut self, kind: &str, definitions: &[Signature]) -> Result<Call, String> {
        let offset = self.offset;
        let ordinal = self.word(kind)?;
        let signature = definitions
            .get(ordinal as usize)
            .ok_or_else(|| format!("byte {offset}: unknown {kind} ordinal {ordinal}"))?;
        let mut arguments = Vec::new();
        for parameter in &signature.parameters {
            let context = format!(
                "{kind} {}.{} (expected {} arguments)",
                signature.name,
                parameter.name,
                signature.parameters.len()
            );
            let mode = self.word(&context)?;
            let word = self.word(&context)?;
            let value = match mode {
                0 => match parameter.value_type {
                    ValueType::Bool => Value::Bool(word.to_le_bytes()[0] != 0),
                    ValueType::Int => Value::Int(word as i32),
                    ValueType::Float => Value::Float(f32::from_bits(word)),
                    ValueType::String => Value::StringId(word),
                    ValueType::Group => Value::Group(word),
                    ValueType::Tag(_) => Value::Tag(word),
                    ValueType::Enum(_) => Value::Enum(word),
                },
                1 => Value::Field(word),
                2 => Value::Query(word),
                _ => Value::Unknown { mode, word },
            };
            arguments.push(Argument {
                value_type: parameter.value_type.clone(),
                value,
            });
        }
        Ok(Call {
            offset,
            ordinal,
            name: signature.name.clone(),
            arguments,
            return_type: signature.return_type.clone(),
        })
    }
}

fn decode(payload: &str) -> Result<Vec<u8>, String> {
    let mut chars = payload.bytes().filter(|byte| !byte.is_ascii_whitespace());
    let nibble = |byte| match byte {
        b'A'..=b'P' => Ok(byte - b'A'),
        _ => Err(format!("invalid payload character {byte:#x}")),
    };
    let mut decoded = Vec::new();
    while let Some(low) = chars.next() {
        let high = chars.next().ok_or("unpaired payload character")?;
        decoded.push(nibble(low)? | (nibble(high)? << 4));
    }
    Ok(decoded)
}

fn read_strings(data: &[u8]) -> Result<BTreeMap<u32, Vec<u8>>, String> {
    let mut reader = Reader { data, offset: 0 };
    let mut strings = BTreeMap::new();
    for _ in 0..reader.word("compiled string count")? {
        let id = reader.word("compiled string id")?;
        let text = reader.text_bytes("compiled string")?.to_vec();
        if strings.insert(id, text).is_some() {
            return Err(format!("duplicate compiled string id {id}"));
        }
    }
    Ok(strings)
}

pub fn parse_mission(text: &str, schema: &Schema) -> Result<Option<Script>, String> {
    let root = crate::rse::xml::parse(text)?;
    let source = root
        .child("ScriptSource")
        .or_else(|| root.child("Editor")?.child("ScriptSource"));
    let compiled = root
        .child("ScriptCompiled")
        .or_else(|| root.child("Engine")?.child("ScriptCompiled"));
    let Some(source) = source else {
        return if compiled.is_some() {
            Err("ScriptCompiled is present without ScriptSource".into())
        } else {
            Ok(None)
        };
    };
    let source = decode(&source.text).map_err(|error| format!("ScriptSource: {error}"))?;
    let mut script =
        parse_source(&source, schema).map_err(|error| format!("ScriptSource: {error}"))?;
    if let Some(compiled) = compiled {
        script.strings = decode(&compiled.text)
            .and_then(|data| read_strings(&data))
            .map_err(|error| format!("ScriptCompiled: {error}"))?;
    }
    for field in &script.fields {
        if let FieldDefault::StringId(id) = field.default
            && !script.strings.contains_key(&id)
        {
            script
                .mismatches
                .push(format!("field {}: unknown string {id}", field.name));
        }
    }
    for trigger in &script.triggers {
        for call in trigger.calls() {
            for argument in &call.arguments {
                if let Value::StringId(id) = argument.value
                    && !script.strings.contains_key(&id)
                {
                    script.mismatches.push(format!(
                        "byte {}: {} references unknown string {id}",
                        call.offset, call.name,
                    ));
                }
            }
        }
    }
    Ok(Some(script))
}

/// Read the decoded editor source. The schema supplies call arity and literal types.
pub fn parse_source(data: &[u8], schema: &Schema) -> Result<Script, String> {
    let mut reader = Reader { data, offset: 0 };
    let mut script = Script {
        fields: Vec::new(),
        tags: Vec::new(),
        strings: BTreeMap::new(),
        triggers: Vec::new(),
        mismatches: Vec::new(),
    };
    for _ in 0..reader.word("field count")? {
        let id = reader.word("field id")?;
        let kind = reader.word("field kind")?;
        let name = reader.text("field name")?;
        let word = reader.word("field default")?;
        let default = match kind {
            0 => FieldDefault::Int(word as i32),
            2 => FieldDefault::StringId(word),
            _ => {
                script
                    .mismatches
                    .push(format!("field {name}: unknown kind {kind}"));
                FieldDefault::Unknown { kind, word }
            }
        };
        script.fields.push(Field { id, name, default });
    }
    loop {
        let count = reader.word("tag count or end marker")?;
        if count == u32::MAX {
            break;
        }
        let tag_type = reader.text("tag type")?;
        if tag_type != "Group" && !schema.tags.iter().any(|tag| tag.name == tag_type) {
            script
                .mismatches
                .push(format!("unknown tag type {tag_type}"));
        }
        for _ in 0..count {
            script.tags.push(Tag {
                id: reader.word("tag id")?,
                tag_type: tag_type.clone(),
                name: reader.text("tag name")?,
                flags: reader.bytes(size_of::<u8>(), "tag flags")?[0],
            });
        }
    }
    for _ in 0..reader.word("trigger count")? {
        let group = reader.word("trigger group")?;
        let event = reader.call("event", &schema.events)?;
        let mut responses = Vec::new();
        for _ in 0..reader.word("response count")? {
            responses.push(reader.call("response", &schema.responses)?);
        }
        let mut queries = BTreeMap::new();
        for _ in 0..reader.word("query count")? {
            let id = reader.word("query id")?;
            let query = reader.call("query", &schema.queries)?;
            if queries.insert(id, query).is_some() {
                return Err(format!("byte {}: duplicate query id {id}", reader.offset));
            }
        }
        let comment = reader.text("trigger comment")?;
        let trigger = Trigger {
            group: (group != u32::MAX).then_some(group),
            event,
            responses,
            queries,
            comment,
        };
        validate(&trigger, &script.fields, schema, &mut script.mismatches);
        script.triggers.push(trigger);
    }
    if reader.offset != data.len() {
        return Err(format!(
            "byte {}: trailing data after trigger table",
            reader.offset
        ));
    }
    Ok(script)
}

fn validate(trigger: &Trigger, fields: &[Field], schema: &Schema, mismatches: &mut Vec<String>) {
    for call in trigger.calls() {
        for (index, argument) in call.arguments.iter().enumerate() {
            let issue = match (&argument.value, &argument.value_type) {
                (Value::Unknown { mode, .. }, _) => Some(format!("unknown argument mode {mode}")),
                (Value::Field(id), expected) => match fields.iter().find(|field| field.id == *id) {
                    Some(field) => match (&field.default, expected) {
                        (FieldDefault::Int(_), ValueType::Int)
                        | (FieldDefault::StringId(_), ValueType::String) => None,
                        _ => Some(format!(
                            "field {} has the wrong type for {expected:?}",
                            field.name
                        )),
                    },
                    None => Some(format!("unknown script field {id}")),
                },
                (Value::Query(id), expected) => match trigger.queries.get(id) {
                    Some(query)
                        if query
                            .return_type
                            .as_ref()
                            .is_some_and(|actual| schema.accepts(expected, actual)) =>
                    {
                        None
                    }
                    Some(query) => Some(format!(
                        "query {} returns {:?}, expected {expected:?}",
                        query.name, query.return_type
                    )),
                    None => Some(format!("unknown query reference {id}")),
                },
                (Value::Enum(index), ValueType::Enum(name))
                    if !schema.enums.iter().any(|entry| {
                        entry.name == *name && (*index as usize) < entry.variants.len()
                    }) =>
                {
                    Some(format!("unknown {name} variant ordinal {index}"))
                }
                _ => None,
            };
            if let Some(issue) = issue {
                mismatches.push(format!(
                    "byte {}: {} argument {}: {issue}",
                    call.offset,
                    call.name,
                    index + 1
                ));
            }
        }
    }
}
