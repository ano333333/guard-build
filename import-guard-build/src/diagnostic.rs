//! Violations, declaration errors and warnings as data: a code, a message without
//! positions, a primary location and notes. [`Diagnostic`]'s `Display` is the text
//! `check` prints from build.rs.
use std::{cmp::Ordering, fmt};

/// A range of a source file. Lines and columns start at 1, columns count characters and
/// the end is exclusive. `Display` prints `file:line`, without the column.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Location {
    /// The path as the analysis read it, like [`crate::Block::site`].
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    Error,
    Warning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    /// A reference an `outgoing` rule rejects.
    Outgoing,
    /// A reference an `incoming` or `incoming(kind)` rule rejects.
    Incoming,
    Acyclic,
    DenyTransitive,
    /// A declaration that does not parse or resolve.
    Declaration,
    /// Rules that contradict each other: ambiguous specificity, different defaults or an
    /// allow overlapping a forbid.
    Conflict,
    /// A warning, with its lint name such as `unused_allow`.
    Lint(&'static str),
}

impl Code {
    /// `outgoing`, `deny_transitive`, `unused_allow` and so on. Tools print it as
    /// `import_guard::<name>`.
    pub fn name(self) -> &'static str {
        match self {
            Code::Outgoing => "outgoing",
            Code::Incoming => "incoming",
            Code::Acyclic => "acyclic",
            Code::DenyTransitive => "deny_transitive",
            Code::Declaration => "declaration",
            Code::Conflict => "conflict",
            Code::Lint(name) => name,
        }
    }
}

/// Something a diagnostic adds to its message.
///
/// - `rule`: a rule the diagnostic is about; `message` is its declaration and `location`
///   where it is written.
/// - `step`: one reference of a reported path; `message` is `from -> to`.
/// - `reason`: the text of the rule's `reason = "..."`, without a location. It follows
///   the `rule` note it explains.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Note {
    pub label: String,
    pub message: String,
    pub location: Option<Location>,
}

impl Note {
    pub(crate) fn rule(declaration: String, location: &Location) -> Self {
        Self {
            label: "rule".into(),
            message: declaration,
            location: Some(location.clone()),
        }
    }

    pub(crate) fn reason(text: &str) -> Self {
        Self {
            label: "reason".into(),
            message: text.into(),
            location: None,
        }
    }
}

/// One error or warning of an analysis.
///
/// | kind | `location` | `rule` | `rule` notes | `reason` note |
/// |---|---|---|---|---|
/// | direct violation | the reference | the rule that rejects it | that rule | of that rule |
/// | path violation | the first step | the `acyclic()` or `deny_transitive` rule | that rule | of that rule |
/// | declaration error | the failing token, or the rule whose target does not resolve | - | - | - |
/// | conflict | the first rule the message names | that rule | both rules | - |
/// | warning | the rule, or `for` of `unmatched_selector` | the rule, if any | - | of the `allow`, for `unused_allow` |
///
/// A rule without `reason = "..."` adds no `reason` note. When several rules of one
/// module and direction declare the default that rejects a reference (two
/// `default(local, deny)`, two `allow_only`, or one of each), `rule` is the first of them
/// and the reason is that of the first one, in declaration order, that has a reason.
///
/// `no_declarations` is about the whole crate: it has no location and its message
/// starts with the crate root path.
///
/// `message` holds no position, except that a conflict and `redundant_rule` keep their
/// wording, which names the other rule with its `file:line`.
///
/// Diagnostics order by file, line, column and message; one without a location comes
/// first.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Diagnostic {
    pub level: Level,
    pub code: Code,
    pub message: String,
    pub location: Option<Location>,
    /// Index into [`crate::Analysis::rules`].
    pub rule: Option<usize>,
    pub notes: Vec<Note>,
}

impl Diagnostic {
    /// The location of the first `rule` note.
    pub fn rule_location(&self) -> Option<&Location> {
        self.notes
            .iter()
            .find(|n| n.label == "rule")
            .and_then(|n| n.location.as_ref())
    }
}

impl Diagnostic {
    fn place(&self) -> Option<(&str, usize, usize)> {
        let location = self.location.as_ref()?;
        Some((&location.file, location.line, location.column))
    }
}

impl Ord for Diagnostic {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.place(), &self.message)
            .cmp(&(other.place(), &other.message))
            .then_with(|| {
                (
                    self.level,
                    self.code,
                    &self.location,
                    self.rule,
                    &self.notes,
                )
                    .cmp(&(
                        other.level,
                        other.code,
                        &other.location,
                        other.rule,
                        &other.notes,
                    ))
            })
    }
}

impl PartialOrd for Diagnostic {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The first line depends on the code:
///
/// | code | first line |
/// |---|---|
/// | `Outgoing`, `Incoming` | `{location}: {message} at {rule location}` |
/// | `Acyclic`, `DenyTransitive` | `{message} at {rule location}` |
/// | `Declaration` | `{location}: {message}` |
/// | `Conflict` | `{message}` |
/// | `Lint(name)` | `{name}: {location}: {message}` |
///
/// A missing location is left out with its separator. Every note except `rule` follows on
/// its own line, indented by two spaces: `{location}: {message}` with a location, else
/// `{label}: {message}`, so a reason reads `  reason: {text}`. Further lines of a message,
/// which only a reason can have, are indented by four spaces.
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (lint, at_primary, at_rule) = match self.code {
            Code::Outgoing | Code::Incoming => (None, true, true),
            Code::Acyclic | Code::DenyTransitive => (None, false, true),
            Code::Declaration => (None, true, false),
            Code::Conflict => (None, false, false),
            Code::Lint(name) => (Some(name), true, false),
        };
        if let Some(name) = lint {
            write!(f, "{name}: ")?;
        }
        if let Some(location) = self.location.as_ref().filter(|_| at_primary) {
            write!(f, "{location}: ")?;
        }
        f.write_str(&self.message)?;
        if let Some(location) = self.rule_location().filter(|_| at_rule) {
            write!(f, " at {location}")?;
        }
        for note in self.notes.iter().filter(|n| n.label != "rule") {
            match &note.location {
                Some(location) => write!(f, "\n  {location}: {}", note.message)?,
                None => {
                    let message = note.message.replace('\n', "\n    ");
                    write!(f, "\n  {}: {message}", note.label)?
                }
            }
        }
        Ok(())
    }
}

/// The `Display` text of each diagnostic, in the given order, with every distinct text
/// once. Two references on one line to the same item are two diagnostics that differ
/// only by column, which `Display` does not print, so output that lists these texts
/// goes through here to show such a line once.
pub fn display_lines<'a>(diagnostics: impl IntoIterator<Item = &'a Diagnostic>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    diagnostics
        .into_iter()
        .map(ToString::to_string)
        .filter(|text| seen.insert(text.clone()))
        .collect()
}

/// Sort by file, line, column and message, and keep one of each equal diagnostic.
pub(crate) fn normalize(diagnostics: &mut Vec<Diagnostic>) {
    diagnostics.sort();
    diagnostics.dedup();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(file: &str, line: usize, column: usize) -> Location {
        Location {
            file: file.into(),
            line,
            column,
            end_line: line,
            end_column: column + 1,
        }
    }

    fn diagnostic(code: Code, message: &str, location: Option<Location>) -> Diagnostic {
        Diagnostic {
            level: Level::Error,
            code,
            message: message.into(),
            location,
            rule: None,
            notes: vec![],
        }
    }

    #[test]
    fn display_follows_the_code() {
        let rule = Note::rule("outgoing deny(crate::b)".into(), &at("lib.rs", 2, 5));
        let step = Note {
            label: "step".into(),
            message: "crate::a -> crate::b".into(),
            location: Some(at("a.rs", 7, 1)),
        };
        let mut direct = diagnostic(
            Code::Outgoing,
            "crate::a -> crate::b::X violates outgoing deny(crate::b)",
            Some(at("a.rs", 7, 9)),
        );
        direct.notes = vec![rule.clone()];
        assert_eq!(
            direct.to_string(),
            "a.rs:7: crate::a -> crate::b::X violates outgoing deny(crate::b) at lib.rs:2"
        );
        let mut path = diagnostic(
            Code::Acyclic,
            "crate::a -> crate::b violates acyclic()",
            Some(at("a.rs", 7, 1)),
        );
        path.notes = vec![rule.clone(), step];
        assert_eq!(
            path.to_string(),
            "crate::a -> crate::b violates acyclic() at lib.rs:2\n  a.rs:7: crate::a -> crate::b"
        );
        assert_eq!(
            diagnostic(Code::Declaration, "expected `;`", Some(at("lib.rs", 3, 1))).to_string(),
            "lib.rs:3: expected `;`"
        );
        let mut conflict = diagnostic(Code::Conflict, "a at lib.rs:1 and b at lib.rs:2", None);
        conflict.location = Some(at("lib.rs", 1, 1));
        conflict.notes = vec![rule];
        assert_eq!(conflict.to_string(), "a at lib.rs:1 and b at lib.rs:2");
        let lint = Code::Lint("unused_allow");
        assert_eq!(
            diagnostic(lint, "unused", Some(at("lib.rs", 4, 2))).to_string(),
            "unused_allow: lib.rs:4: unused"
        );
        assert_eq!(
            diagnostic(lint, "lib.rs: none", None).to_string(),
            "unused_allow: lib.rs: none"
        );
        assert_eq!(lint.name(), "unused_allow");
        assert_eq!(Code::DenyTransitive.name(), "deny_transitive");
    }

    #[test]
    fn a_reason_follows_the_first_line_and_indents_its_further_lines() {
        let rule = Note::rule("outgoing deny(crate::b)".into(), &at("lib.rs", 2, 5));
        let mut direct = diagnostic(
            Code::Outgoing,
            "crate::a -> crate::b::X violates outgoing deny(crate::b)",
            Some(at("a.rs", 7, 9)),
        );
        direct.notes = vec![rule.clone(), Note::reason("go through\nRequest")];
        assert_eq!(
            direct.to_string(),
            "a.rs:7: crate::a -> crate::b::X violates outgoing deny(crate::b) at lib.rs:2\n  \
             reason: go through\n    Request"
        );
        let mut unused = diagnostic(
            Code::Lint("unused_allow"),
            "unused allow(::x) in crate::a",
            Some(at("lib.rs", 4, 2)),
        );
        unused.notes = vec![Note::reason("kept")];
        assert_eq!(
            unused.to_string(),
            "unused_allow: lib.rs:4: unused allow(::x) in crate::a\n  reason: kept"
        );
        // Diagnostics that differ only by their reason are different lines.
        let mut other = unused.clone();
        other.notes = vec![Note::reason("dropped")];
        assert_eq!(display_lines(&[unused.clone(), other, unused]).len(), 2);
    }

    #[test]
    fn display_lines_print_diagnostics_that_differ_only_by_column_once() {
        let d = |line, column, message| {
            diagnostic(Code::Declaration, message, Some(at("a.rs", line, column)))
        };
        let all = [
            d(2, 3, "x"),
            d(2, 9, "x"),
            d(2, 9, "y"),
            d(3, 1, "x"),
            d(2, 3, "x"),
        ];
        assert_eq!(display_lines(&all), ["a.rs:2: x", "a.rs:2: y", "a.rs:3: x"]);
    }

    #[test]
    fn diagnostics_sort_by_position_then_message_and_merge_duplicates() {
        let d = |file, line, column, message| {
            diagnostic(Code::Declaration, message, Some(at(file, line, column)))
        };
        let mut all = vec![
            d("b.rs", 1, 1, "x"),
            d("a.rs", 10, 1, "x"),
            d("a.rs", 2, 7, "x"),
            d("a.rs", 2, 3, "y"),
            d("a.rs", 2, 3, "x"),
            diagnostic(Code::Conflict, "z", None),
            d("a.rs", 2, 3, "x"),
        ];
        normalize(&mut all);
        let order: Vec<_> = all
            .iter()
            .map(|d| {
                let place = d
                    .location
                    .as_ref()
                    .map(|l| (l.file.as_str(), l.line, l.column));
                (place, d.message.as_str())
            })
            .collect();
        assert_eq!(
            order,
            [
                (None, "z"),
                (Some(("a.rs", 2, 3)), "x"),
                (Some(("a.rs", 2, 3)), "y"),
                (Some(("a.rs", 2, 7)), "x"),
                (Some(("a.rs", 10, 1)), "x"),
                (Some(("b.rs", 1, 1)), "x"),
            ]
        );
    }
}
