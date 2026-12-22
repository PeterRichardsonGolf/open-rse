use super::{mission, sdf};

#[test]
fn reads_schema_and_preserves_overloads() {
    let schema = sdf::parse(
        r#"
        /* enum spanning lines */
        enum Test { "on", // comment
                    "off" };
        tag Base;
        tag Derived : Base;
        event Start(float time=1.5);
        void Show(string text="a, b // c", Test value="off") "Show";
        query int Get(int value=-3) "Integer";
        query float Get(float value) "Number";
    "#,
    )
    .unwrap();
    assert_eq!(schema.enums[0].variants, ["on", "off"]);
    assert_eq!(schema.tags[1].parent.as_deref(), Some("Base"));
    assert_eq!(
        schema.events[0].parameters[0].default,
        Some(sdf::DefaultValue::Float(1.5))
    );
    assert_eq!(
        schema.responses[0].parameters[0].default,
        Some(sdf::DefaultValue::String("a, b // c".into()))
    );
    assert_eq!(
        schema.responses[0].parameters[1].default,
        Some(sdf::DefaultValue::Enum(1))
    );
    assert_eq!(schema.queries.len(), 2);
    assert_eq!(
        schema.queries[0].parameters[0].default,
        Some(sdf::DefaultValue::Int(-3))
    );
    assert_eq!(schema.queries[1].return_type, Some(sdf::ValueType::Float));
    assert!(sdf::parse("event Start(bogus value);").is_err());
    assert!(sdf::parse("void Show(int value=oops);").is_err());
}

#[test]
fn reads_script_source_and_reports_bad_calls() {
    let schema =
        sdf::parse("event Start(); void ContinueIf(bool test); query bool Check(int v);").unwrap();
    let mut bytes: Vec<u8> = [
        0u32,
        u32::MAX,
        1,
        u32::MAX,
        0,
        1,
        0,
        2,
        8,
        1,
        8,
        0,
        0,
        42,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let parsed = mission::parse_source(&bytes, &schema).unwrap();
    let block = &parsed.triggers[0];
    assert_eq!(block.event.name, "Start");
    assert_eq!(block.responses[0].name, "ContinueIf");
    assert_eq!(block.conditions().count(), 1);
    assert!(parsed.mismatches.is_empty());

    bytes[32..36].copy_from_slice(&9u32.to_le_bytes());
    let parsed = mission::parse_source(&bytes, &schema).unwrap();
    assert!(parsed.mismatches[0].contains("unknown query reference 9"));
    assert!(matches!(
        parsed.triggers[0].responses[0].arguments[0].value,
        mission::Value::Query(9)
    ));

    bytes[24..28].copy_from_slice(&42u32.to_le_bytes());
    let error = mission::parse_source(&bytes, &schema).unwrap_err();
    assert!(error.contains("unknown response ordinal 42"), "{error}");

    bytes[24..28].copy_from_slice(&0u32.to_le_bytes());
    bytes.truncate(32);
    let error = mission::parse_source(&bytes, &schema).unwrap_err();
    assert!(
        error.contains("ContinueIf.test (expected 1 arguments)"),
        "{error}"
    );
}

fn original_games() -> impl Iterator<Item = (&'static str, &'static str, std::path::PathBuf)> {
    [
        ("RR_GR_SCRIPT_DATA", "ike.sdf"),
        ("RR_SOAF_SCRIPT_DATA", "SOAF.sdf"),
    ]
    .into_iter()
    .filter_map(|(var, filename)| match std::env::var_os(var) {
        Some(root) => Some((var, filename, root.into())),
        None => {
            println!("SKIPPED {var} is unset");
            None
        }
    })
}

#[test]
fn original_schema_declarations() {
    for (game, filename, root) in original_games() {
        let text = std::fs::read_to_string(root.join(filename)).unwrap();
        let schema = sdf::parse(&text).unwrap_or_else(|error| panic!("{filename}: {error}"));
        let actual = [
            schema.enums.len(),
            schema.tags.len(),
            schema.events.len(),
            schema.responses.len(),
            schema.queries.len(),
        ];
        let expected = ["enum", "tag", "event", "void", "query"].map(|kind| {
            text.lines()
                .filter(|line| line.split_whitespace().next() == Some(kind))
                .count()
        });
        println!("{game} {filename} enums, tags, events, responses, queries = {actual:?}");
        assert_eq!(actual, expected);
    }
}

fn files_in(dir: &std::path::Path, paths: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            files_in(&entry.path(), paths);
        } else {
            paths.push(entry.path());
        }
    }
}

#[test]
fn original_mission_scripts() {
    let mut failures = Vec::new();
    for (game, filename, root) in original_games() {
        let schema = sdf::parse(&std::fs::read_to_string(root.join(filename)).unwrap()).unwrap();
        let mut paths = Vec::new();
        files_in(&root.join("Mods/Origmiss"), &mut paths);
        paths.sort();

        let mut candidates = 0;
        let mut scripts = 0;
        let mut source_sections = 0;
        let mut triggers = 0;
        let mut conditions = 0;
        let mut responses = 0;
        let mut queries = 0;
        for path in paths {
            let known_extension =
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("mis") || ext.eq_ignore_ascii_case("gtf")
                    });
            let bytes = std::fs::read(&path).unwrap();
            let source = b"<ScriptSource>";
            let compiled = b"<ScriptCompiled>";
            let has_source = bytes
                .windows(source.len())
                .any(|part| part.eq_ignore_ascii_case(source));
            if !known_extension
                && !has_source
                && !bytes
                    .windows(compiled.len())
                    .any(|part| part.eq_ignore_ascii_case(compiled))
            {
                continue;
            }
            candidates += 1;
            if has_source {
                source_sections += 1;
            }
            let label = path.strip_prefix(&root).unwrap().display();
            match mission::parse_mission(&String::from_utf8_lossy(&bytes), &schema) {
                Ok(Some(script)) => {
                    scripts += 1;
                    triggers += script.triggers.len();
                    for trigger in &script.triggers {
                        conditions += trigger.conditions().count();
                        responses += trigger.responses.len();
                        queries += trigger.queries.len();
                    }
                    for issue in script.mismatches {
                        failures.push(format!("{game} {label}: {issue}"));
                    }
                }
                Ok(None) if has_source => failures.push(format!(
                    "{game} {label}: found a source section, but the reader returned no script"
                )),
                Ok(None) => {}
                Err(error) => failures.push(format!("{game} {label}: {error}")),
            }
        }
        println!(
            "{game}: {candidates} candidate files, {scripts} scripts, {triggers} triggers, \
             {conditions} conditional responses, {responses} total responses, {queries} queries"
        );
        if scripts != source_sections || scripts == 0 {
            failures.push(format!(
                "{game}: read {scripts} of {source_sections} source sections"
            ));
        }
    }
    for issue in &failures {
        println!("{issue}");
    }
    assert!(failures.is_empty(), "{} script mismatches", failures.len());
}

#[test]
fn reads_mission_container_and_string_pool() {
    fn encode(words: &[u32], suffix: &[u8]) -> String {
        let mut text = String::new();
        for byte in words
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .chain(suffix.iter().copied())
        {
            text.push(char::from(b'A' + (byte & 0x0f)));
            text.push(char::from(b'A' + (byte >> 4)));
        }
        text
    }

    let schema = sdf::parse("event Start(); void Show(string value);").unwrap();
    let source = encode(&[0, u32::MAX, 1, u32::MAX, 0, 1, 0, 0, 7, 0, 0], b"");
    let compiled = encode(&[1, 7, 3], b"abc");
    let game_type = format!(
        "<GameTypeFile><ScriptCompiled>{compiled}</ScriptCompiled>
         <ScriptSource>{source}</ScriptSource></GameTypeFile>"
    );
    let mission_file = format!(
        "<MissionFile><Engine><ScriptCompiled>{compiled}</ScriptCompiled></Engine>
         <Editor><ScriptSource>{source}</ScriptSource></Editor></MissionFile>"
    );
    for xml in [game_type, mission_file] {
        let script = mission::parse_mission(&xml, &schema).unwrap().unwrap();
        assert!(matches!(
            script.triggers[0].responses[0].arguments[0].value,
            mission::Value::StringId(7)
        ));
        assert_eq!(script.strings[&7], b"abc");
    }
    let compiled_only = format!(
        "<MissionFile><Engine><ScriptCompiled>{compiled}</ScriptCompiled></Engine></MissionFile>"
    );
    assert_eq!(
        mission::parse_mission(&compiled_only, &schema).unwrap_err(),
        "ScriptCompiled is present without ScriptSource"
    );
    assert!(
        mission::parse_mission(
            "<MissionFile><ScriptSource>ZB</ScriptSource></MissionFile>",
            &schema
        )
        .is_err()
    );
}
