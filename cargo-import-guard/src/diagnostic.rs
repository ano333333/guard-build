//! import-guard errors and warnings as rustc prints them: JSON lines under
//! `--error-format=json`, which Cargo renders, counts and caches for replay, or plain
//! `level: message` lines otherwise.
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

impl Level {
    fn keyword(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warning => "warning",
        }
    }
}

/// The first `file.rs:line` in the first line of a message, such as the site that
/// starts `src/lib.rs:3: ...` or follows a lint name or `at`.
pub fn location(message: &str) -> Option<(&str, usize)> {
    let first = message.lines().next()?;
    first.split_whitespace().find_map(|word| {
        let word = word.trim_end_matches([':', ',', ')']);
        let (file, line) = word.rsplit_once(':')?;
        let line = line.parse().ok()?;
        file.ends_with(".rs").then_some((file, line))
    })
}

/// Rustc's span of a whole line, with byte offsets when the file can be read.
fn span(file: &str, line: usize) -> Value {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let start: usize = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum();
    let content = text
        .get(start..)
        .and_then(|rest| rest.lines().next())
        .unwrap_or_default();
    json!({
        "file_name": file,
        "byte_start": start,
        "byte_end": start + content.len(),
        "line_start": line,
        "line_end": line,
        "column_start": 1,
        "column_end": content.chars().count() + 1,
        "is_primary": true,
        "text": [{
            "text": content,
            "highlight_start": 1,
            "highlight_end": content.chars().count() + 1,
        }],
        "label": null,
        "suggested_replacement": null,
        "suggestion_applicability": null,
        "expansion": null,
    })
}

/// Write paths below `cwd` relative to it, as rustc does for workspace members.
pub fn relative(message: &str, cwd: Option<&Path>) -> String {
    match cwd {
        Some(cwd) => message.replace(&format!("{}/", cwd.display()), ""),
        None => message.to_owned(),
    }
}

/// One diagnostic as a rustc JSON line. The message keeps the analyzer's text; the span
/// points at its location so editors can jump there.
pub fn json_line(level: Level, message: &str) -> String {
    let message = format!("import-guard: {message}");
    let (spans, arrow) = match location(&message) {
        Some((file, line)) => (vec![span(file, line)], format!("\n  --> {file}:{line}:1")),
        None => (vec![], String::new()),
    };
    let mut lines = message.lines();
    let head = lines.next().unwrap_or_default();
    let rest: String = lines.map(|l| format!("\n   = {l}")).collect();
    let rendered = format!("{}: {head}{arrow}{rest}\n\n", level.keyword());
    json!({
        "$message_type": "diagnostic",
        "message": message,
        "code": null,
        "level": level.keyword(),
        "spans": spans,
        "children": [],
        "rendered": rendered,
    })
    .to_string()
}

/// One diagnostic as `check` and `graph` print it without JSON.
pub fn human_line(level: Level, message: &str) -> String {
    format!(
        "{}: import-guard: {}",
        level.keyword(),
        message.replace('\n', "\n       ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_follow_sites_and_lint_names() {
        assert_eq!(
            location("src/a.rs:3: crate::a -> ::x violates outgoing at src/lib.rs:2"),
            Some(("src/a.rs", 3))
        );
        assert_eq!(
            location("unused_allow: src/lib.rs:12: unused allow(::x) in crate"),
            Some(("src/lib.rs", 12))
        );
        assert_eq!(
            location(
                "crate::a -> crate::b violates deny_transitive(crate::c) at src/lib.rs:1\n  src/x.rs:4: step"
            ),
            Some(("src/lib.rs", 1))
        );
        assert_eq!(location("no location"), None);
    }

    #[test]
    fn json_lines_are_rustc_diagnostics() {
        let line = json_line(
            Level::Warning,
            "unused_allow: missing.rs:2: unused allow(::x)",
        );
        let value: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["$message_type"], "diagnostic");
        assert_eq!(value["level"], "warning");
        assert_eq!(value["spans"][0]["file_name"], "missing.rs");
        assert_eq!(value["spans"][0]["line_start"], 2);
        assert_eq!(
            value["rendered"],
            "warning: import-guard: unused_allow: missing.rs:2: unused allow(::x)\n  --> missing.rs:2:1\n\n"
        );
    }
}
