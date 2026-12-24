//! import-guard errors and warnings as rustc prints them: JSON lines under
//! `--error-format=json`, which Cargo renders, counts and caches for replay, or plain
//! `level: message` lines otherwise.
use import_guard_build::{Diagnostic, Level, Location, Note};
use serde_json::{Value, json};
use std::path::Path;

fn keyword(level: Level) -> &'static str {
    match level {
        Level::Error => "error",
        Level::Warning => "warning",
    }
}

/// `file:line:column`, as rustc writes a position.
fn position(location: &Location) -> String {
    format!("{location}:{}", location.column)
}

/// Rustc's span of a location in the file with the text `source`, which gives the byte
/// offsets and the source lines. They are 0 and empty for an empty `source`.
fn span(location: &Location, source: &str) -> Value {
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    // Line and column start at 1; a position past the text is its end.
    let offset = |line: usize, column: usize| {
        let before: usize = lines.iter().take(line - 1).map(|l| l.len()).sum();
        let text = lines.get(line - 1).copied().unwrap_or_default();
        let within = text.char_indices().nth(column - 1);
        before + within.map_or(text.len(), |(index, _)| index)
    };
    let text: Vec<_> = (location.line..=location.end_line)
        .filter_map(|line| {
            let text = lines.get(line - 1)?.trim_end_matches(['\n', '\r']);
            let start = if line == location.line {
                location.column
            } else {
                1
            };
            let end = if line == location.end_line {
                location.end_column
            } else {
                text.chars().count() + 1
            };
            Some(json!({"text": text, "highlight_start": start, "highlight_end": end}))
        })
        .collect();
    json!({
        "file_name": location.file,
        "byte_start": offset(location.line, location.column),
        "byte_end": offset(location.end_line, location.end_column),
        "line_start": location.line,
        "line_end": location.end_line,
        "column_start": location.column,
        "column_end": location.end_column,
        "is_primary": true,
        "text": text,
        "label": null,
        "suggested_replacement": null,
        "suggestion_applicability": null,
        "expansion": null,
    })
}

/// Write paths below `cwd` relative to it, as rustc does for workspace members. A reason
/// is the author's text and stays as written.
pub fn relative(diagnostic: &Diagnostic, cwd: Option<&Path>) -> Diagnostic {
    let Some(cwd) = cwd else {
        return diagnostic.clone();
    };
    let prefix = format!("{}/", cwd.display());
    let text = |text: &str| text.replace(&prefix, "");
    let place = |location: &Option<Location>| {
        location.as_ref().map(|l| Location {
            file: text(&l.file),
            ..l.clone()
        })
    };
    Diagnostic {
        message: text(&diagnostic.message),
        location: place(&diagnostic.location),
        notes: diagnostic
            .notes
            .iter()
            .map(|note| Note {
                label: note.label.clone(),
                message: if note.label == "reason" {
                    note.message.clone()
                } else {
                    text(&note.message)
                },
                location: place(&note.location),
            })
            .collect(),
        ..diagnostic.clone()
    }
}

/// A note as one line: `rule defined at file:line:column` for a rule, else its message
/// after its position or, without one, its label.
fn note(note: &Note) -> String {
    match &note.location {
        Some(location) if note.label == "rule" => format!("rule defined at {}", position(location)),
        Some(location) => format!("{}: {}", position(location), note.message),
        None => format!("{}: {}", note.label, note.message),
    }
}

/// The diagnostic as rustc lays one out: the level with the code `import_guard::<name>`
/// and the message, the primary position, then one line for each note: `= reason: ...`
/// for a reason, with its further lines indented below it, else `= note: ...`.
fn rendered(diagnostic: &Diagnostic) -> String {
    let mut text = format!(
        "{}[import_guard::{}]: {}\n",
        keyword(diagnostic.level),
        diagnostic.code.name(),
        diagnostic.message
    );
    if let Some(location) = &diagnostic.location {
        text.push_str(&format!("  --> {}\n", position(location)));
    }
    for n in &diagnostic.notes {
        if n.label == "reason" {
            let message = n.message.replace('\n', "\n     ");
            text.push_str(&format!("   = reason: {message}\n"));
        } else {
            text.push_str(&format!("   = note: {}\n", note(n)));
        }
    }
    text.push('\n');
    text
}

/// One diagnostic as a rustc JSON line. The primary span is its location and each note is
/// a child with a span of its own, so editors can jump to the reference and to the rule.
/// A reason is a child without a span whose message is `reason: ...`.
/// A file that cannot be read leaves the byte offsets of its spans at 0.
pub fn json_line(diagnostic: &Diagnostic) -> String {
    let spans = |location: &Option<Location>| {
        location
            .iter()
            .map(|l| span(l, &std::fs::read_to_string(&l.file).unwrap_or_default()))
            .collect::<Vec<_>>()
    };
    let children: Vec<_> = diagnostic
        .notes
        .iter()
        .map(|n| {
            json!({
                "message": note(n),
                "code": null,
                "level": "note",
                "spans": spans(&n.location),
                "children": [],
                "rendered": null,
            })
        })
        .collect();
    json!({
        "$message_type": "diagnostic",
        "message": diagnostic.message,
        "code": {
            "code": format!("import_guard::{}", diagnostic.code.name()),
            "explanation": null,
        },
        "level": keyword(diagnostic.level),
        "spans": spans(&diagnostic.location),
        "children": children,
        "rendered": rendered(diagnostic),
    })
    .to_string()
}

/// Diagnostics as `check` prints them without JSON: after the level, the texts of
/// build.rs, each distinct one once.
pub fn human_lines(level: Level, diagnostics: &[Diagnostic]) -> Vec<String> {
    import_guard_build::display_lines(diagnostics)
        .iter()
        .map(|text| {
            format!(
                "{}: import-guard: {}",
                keyword(level),
                text.replace('\n', "\n       ")
            )
        })
        .collect()
}

/// A failure of the analysis itself, which has no code and no position: as a rustc JSON
/// line when `json`, else as plain text.
pub fn failure(message: &str, json: bool) -> String {
    let text = format!("error: import-guard: {message}");
    if !json {
        return text;
    }
    json!({
        "$message_type": "diagnostic",
        "message": format!("import-guard: {message}"),
        "code": null,
        "level": "error",
        "spans": [],
        "children": [],
        "rendered": format!("{text}\n\n"),
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use import_guard_build::Code;

    fn at(file: &str, line: usize, column: usize, end_column: usize) -> Location {
        Location {
            file: file.into(),
            line,
            column,
            end_line: line,
            end_column,
        }
    }

    fn violation(file: &str) -> Diagnostic {
        Diagnostic {
            level: Level::Error,
            code: Code::Outgoing,
            message: "crate::ui -> crate::stores::Store violates outgoing deny(crate::stores)"
                .into(),
            location: Some(at(file, 2, 9, 14)),
            rule: Some(0),
            notes: vec![Note {
                label: "rule".into(),
                message: "outgoing deny(crate::stores)".into(),
                location: Some(at("src/ui/mod.rs", 8, 9, 13)),
            }],
        }
    }

    #[test]
    fn spans_count_columns_in_characters_and_offsets_in_bytes() {
        // The reference is `Store` on the second line, after two-byte characters.
        let span = span(&at("ui.rs", 2, 9, 14), "// é\n/* é */ Store::new();\n");
        assert_eq!(
            (&span["line_start"], &span["column_start"]),
            (&json!(2), &json!(9))
        );
        assert_eq!(
            (&span["line_end"], &span["column_end"]),
            (&json!(2), &json!(14))
        );
        // `é` is two bytes: 6 for the first line, 9 before `Store`.
        assert_eq!(
            (&span["byte_start"], &span["byte_end"]),
            (&json!(15), &json!(20))
        );
        assert_eq!(
            span["text"],
            json!([{"text": "/* é */ Store::new();", "highlight_start": 9, "highlight_end": 14}])
        );
        // A span over several lines highlights each to its end.
        let location = Location {
            end_line: 2,
            end_column: 3,
            ..at("ui.rs", 1, 4, 0)
        };
        let span = super::span(&location, "ab cd\r\nef\n");
        assert_eq!(
            (&span["byte_start"], &span["byte_end"]),
            (&json!(3), &json!(9))
        );
        assert_eq!(
            span["text"],
            json!([
                {"text": "ab cd", "highlight_start": 4, "highlight_end": 6},
                {"text": "ef", "highlight_start": 1, "highlight_end": 3},
            ])
        );
    }

    #[test]
    fn json_lines_are_rustc_diagnostics_with_a_code_and_spans() {
        // Neither file exists here: the spans keep their lines and columns.
        let file = "src/ui.rs";
        let value: Value = serde_json::from_str(&json_line(&violation(file))).unwrap();
        assert_eq!(value["$message_type"], "diagnostic");
        assert_eq!(value["level"], "error");
        assert_eq!(
            value["message"],
            "crate::ui -> crate::stores::Store violates outgoing deny(crate::stores)"
        );
        assert_eq!(
            value["code"],
            json!({"code": "import_guard::outgoing", "explanation": null})
        );
        let span = &value["spans"][0];
        assert_eq!(span["file_name"], file);
        assert_eq!(
            (&span["line_start"], &span["column_start"]),
            (&json!(2), &json!(9))
        );
        assert_eq!(
            (&span["line_end"], &span["column_end"]),
            (&json!(2), &json!(14))
        );
        assert_eq!(
            (&span["byte_start"], &span["byte_end"]),
            (&json!(0), &json!(0))
        );
        assert_eq!(span["is_primary"], true);
        let child = &value["children"][0];
        assert_eq!(child["level"], "note");
        assert_eq!(child["message"], "rule defined at src/ui/mod.rs:8:9");
        assert_eq!(child["spans"][0]["line_start"], 8);
        assert_eq!(child["spans"][0]["column_start"], 9);
        assert_eq!(child["spans"][0]["byte_start"], 0);
        assert_eq!(child["spans"][0]["text"], json!([]));
    }

    #[test]
    fn rendered_text_has_the_code_the_position_and_the_notes() {
        let mut diagnostic = violation("src/ui.rs");
        let value: Value = serde_json::from_str(&json_line(&diagnostic)).unwrap();
        assert_eq!(
            value["rendered"],
            "error[import_guard::outgoing]: crate::ui -> crate::stores::Store violates outgoing deny(crate::stores)\n  \
             --> src/ui.rs:2:9\n   \
             = note: rule defined at src/ui/mod.rs:8:9\n\n"
        );
        // Without JSON, a second reference on the same line prints no second line.
        let mut twin = diagnostic.clone();
        twin.location = Some(at("src/ui.rs", 2, 20, 25));
        assert_eq!(
            human_lines(Level::Error, &[diagnostic.clone(), twin]),
            [
                "error: import-guard: src/ui.rs:2: crate::ui -> crate::stores::Store violates \
              outgoing deny(crate::stores) at src/ui/mod.rs:8"
            ]
        );
        // A path violation lists its steps; a warning has its lint name as the code.
        diagnostic.code = Code::Acyclic;
        diagnostic.notes.push(Note {
            label: "step".into(),
            message: "crate::a -> crate::b".into(),
            location: Some(at("src/a.rs", 3, 5, 6)),
        });
        assert!(rendered(&diagnostic).ends_with(
            "   = note: rule defined at src/ui/mod.rs:8:9\n   \
             = note: src/a.rs:3:5: crate::a -> crate::b\n\n"
        ));
        assert!(
            human_lines(Level::Warning, &[diagnostic.clone()])[0]
                .ends_with("\n         src/a.rs:3: crate::a -> crate::b")
        );
        let warning = Diagnostic {
            level: Level::Warning,
            code: Code::Lint("no_declarations"),
            message: "src/lib.rs: no active architecture! invocation in the crate".into(),
            location: None,
            rule: None,
            notes: vec![],
        };
        let value: Value = serde_json::from_str(&json_line(&warning)).unwrap();
        assert_eq!(value["code"]["code"], "import_guard::no_declarations");
        assert_eq!(value["spans"], json!([]));
        assert_eq!(
            value["rendered"],
            "warning[import_guard::no_declarations]: src/lib.rs: no active architecture! \
             invocation in the crate\n\n"
        );
    }

    #[test]
    fn a_reason_is_a_line_of_its_own_and_a_note_child_without_a_span() {
        let reason = |text: &str| Note {
            label: "reason".into(),
            message: text.into(),
            location: None,
        };
        let mut diagnostic = violation("src/ui.rs");
        diagnostic
            .notes
            .push(reason("UIからの状態変更はRequestを経由すること"));
        let value: Value = serde_json::from_str(&json_line(&diagnostic)).unwrap();
        assert_eq!(
            value["rendered"],
            "error[import_guard::outgoing]: crate::ui -> crate::stores::Store violates outgoing deny(crate::stores)\n  \
             --> src/ui.rs:2:9\n   \
             = note: rule defined at src/ui/mod.rs:8:9\n   \
             = reason: UIからの状態変更はRequestを経由すること\n\n"
        );
        assert_eq!(value["children"].as_array().unwrap().len(), 2);
        let child = &value["children"][1];
        assert_eq!(child["level"], "note");
        assert_eq!(
            child["message"],
            "reason: UIからの状態変更はRequestを経由すること"
        );
        assert_eq!(child["spans"], json!([]));
        assert_eq!(
            human_lines(Level::Error, &[diagnostic.clone()]),
            [
                "error: import-guard: src/ui.rs:2: crate::ui -> crate::stores::Store violates \
                 outgoing deny(crate::stores) at src/ui/mod.rs:8\n         \
                 reason: UIからの状態変更はRequestを経由すること"
            ]
        );
        // Further lines of a reason stay below its first one.
        diagnostic.notes[1] = reason("one\ntwo");
        assert!(
            rendered(&diagnostic).ends_with("   = reason: one\n     two\n\n"),
            "{}",
            rendered(&diagnostic)
        );
        // The author's text is not a path to shorten.
        diagnostic.notes[1] = reason("see /work/app/docs");
        let relative = relative(&diagnostic, Some(Path::new("/work/app")));
        assert_eq!(relative.notes[1].message, "see /work/app/docs");
    }

    #[test]
    fn paths_below_the_working_directory_become_relative() {
        let mut diagnostic = violation("/work/app/src/ui.rs");
        diagnostic.notes[0].location = Some(at("/work/app/src/ui/mod.rs", 8, 9, 13));
        diagnostic.message = "a at /work/app/src/lib.rs:1".into();
        let relative = relative(&diagnostic, Some(Path::new("/work/app")));
        assert_eq!(relative.location.unwrap().file, "src/ui.rs");
        assert_eq!(
            relative.notes[0].location.as_ref().unwrap().file,
            "src/ui/mod.rs"
        );
        assert_eq!(relative.message, "a at src/lib.rs:1");
        assert_eq!(super::relative(&diagnostic, None), diagnostic);
    }

    #[test]
    fn failures_have_no_code() {
        assert_eq!(
            failure("analysis failed: x", false),
            "error: import-guard: analysis failed: x"
        );
        let value: Value = serde_json::from_str(&failure("analysis failed: x", true)).unwrap();
        assert_eq!(value["code"], Value::Null);
        assert_eq!(
            value["rendered"],
            "error: import-guard: analysis failed: x\n\n"
        );
    }
}
