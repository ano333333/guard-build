//! The documentation stays true: every relative link resolves to a file and a heading,
//! every article exists in both languages, and every `architecture!` declaration shown
//! in a Rust code block is accepted by the real parser and resolver.
use import_guard_build::{CfgOptions, inspect};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_owned()
}

/// The names of the Markdown files directly in `dir`.
fn articles(dir: &Path) -> BTreeSet<String> {
    (fs::read_dir(dir).unwrap())
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".md"))
        .collect()
}

/// Every document, as its path relative to the repository and its English or Japanese
/// counterpart.
fn documents() -> Vec<(String, String)> {
    let root = repository();
    let mut found = vec![];
    for name in ["README", "CONTRIBUTING"] {
        found.push((format!("{name}.md"), format!("{name}.ja.md")));
        found.push((format!("{name}.ja.md"), format!("{name}.md")));
    }
    for name in articles(&root.join("docs")) {
        found.push((format!("docs/{name}"), format!("docs/ja/{name}")));
    }
    for name in articles(&root.join("docs/ja")) {
        found.push((format!("docs/ja/{name}"), format!("docs/{name}")));
    }
    found
}

fn read(document: &str) -> String {
    fs::read_to_string(repository().join(document)).unwrap_or_else(|e| panic!("{document}: {e}"))
}

/// The text split into prose lines and fenced code blocks (the info string and the lines
/// of each block).
fn split(text: &str) -> (Vec<&str>, Vec<(&str, String)>) {
    let (mut prose, mut blocks) = (vec![], vec![]);
    let mut open: Option<(&str, String)> = None;
    for line in text.lines() {
        match (&mut open, line.trim_start().strip_prefix("```")) {
            (None, Some(info)) => open = Some((info.trim(), String::new())),
            (Some(_), Some(_)) => blocks.extend(open.take()),
            (Some((_, body)), None) => {
                body.push_str(line);
                body.push('\n');
            }
            (None, None) => prose.push(line),
        }
    }
    assert!(open.is_none(), "unclosed code block");
    (prose, blocks)
}

/// The anchor GitHub gives a heading: lower case, spaces as hyphens, and nothing else
/// but letters, digits, `-` and `_`. A repeated heading gets `-1`, `-2`, ...
fn anchors(text: &str) -> BTreeSet<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut found = BTreeSet::new();
    for line in split(text).0 {
        let title = line.trim_start_matches('#');
        if title.len() == line.len() || !title.starts_with(' ') {
            continue;
        }
        let slug: String = (title.trim().chars())
            .filter_map(|c| match c {
                ' ' => Some('-'),
                '-' | '_' => Some(c),
                c if c.is_alphanumeric() => Some(c),
                _ => None,
            })
            .flat_map(char::to_lowercase)
            .collect();
        let count = seen.entry(slug.clone()).or_default();
        found.insert(match *count {
            0 => slug,
            n => format!("{slug}-{n}"),
        });
        *count += 1;
    }
    found
}

/// The targets of the Markdown links in the prose: whatever stands between `](` and `)`.
fn links(text: &str) -> Vec<String> {
    let mut found = vec![];
    for line in split(text).0 {
        // Only inline links are read, so a reference definition `[name]: target` is refused.
        assert!(
            !(line.starts_with('[') && line.contains("]: ")),
            "reference-style link: {line}"
        );
        let mut rest = line;
        while let Some(start) = rest.find("](") {
            rest = &rest[start + 2..];
            let end = rest.find(')').expect("unclosed link");
            found.push(rest[..end].to_owned());
        }
    }
    found
}

#[test]
fn every_document_has_its_counterpart_and_links_to_it() {
    for (document, counterpart) in documents() {
        assert!(
            repository().join(&counterpart).is_file(),
            "{document} has no counterpart {counterpart}"
        );
        let text = read(&document);
        let first = text.lines().next().unwrap();
        let [target] = &links(first)[..] else {
            panic!("{document}: the first line must be the link to {counterpart}");
        };
        let linked = Path::new(&document).parent().unwrap().join(target);
        assert_eq!(
            fs::canonicalize(repository().join(linked)).ok(),
            fs::canonicalize(repository().join(&counterpart)).ok(),
            "{document}: the first line links to {target}"
        );
    }
}

/// The shape of a document: the level of each heading, and the numbers of code blocks,
/// table rows and list items.
fn shape(text: &str) -> (Vec<usize>, usize, usize, usize) {
    let (prose, blocks) = split(text);
    let headings = (prose.iter())
        .filter(|line| line.trim_start_matches('#').starts_with(' ') && line.starts_with('#'))
        .map(|line| line.len() - line.trim_start_matches('#').len())
        .collect();
    let rows = prose.iter().filter(|line| line.starts_with('|')).count();
    let items = (prose.iter())
        .filter(|line| {
            let line = line.trim_start();
            line.starts_with("- ")
                || line.split_once(". ").is_some_and(|(number, _)| {
                    !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
                })
        })
        .count();
    (headings, blocks.len(), rows, items)
}

/// A translation that drops a section, an example, a table row or a list item shows up
/// here. What the sentences say is not compared.
#[test]
fn both_languages_have_the_same_shape() {
    for (document, counterpart) in documents() {
        assert_eq!(
            shape(&read(&document)),
            shape(&read(&counterpart)),
            "{document} and {counterpart}: headings, code blocks, table rows, list items"
        );
    }
}

#[test]
fn every_relative_link_resolves_to_a_file_and_a_heading() {
    let mut broken = vec![];
    let mut checked = 0;
    for (document, _) in documents() {
        let text = read(&document);
        for link in links(&text) {
            if link.starts_with("http://") || link.starts_with("https://") {
                continue;
            }
            checked += 1;
            let (path, anchor) = match link.split_once('#') {
                Some((path, anchor)) => (path, Some(anchor)),
                None => (&link[..], None),
            };
            let target = match path {
                "" => repository().join(&document),
                path => repository()
                    .join(Path::new(&document).parent().unwrap())
                    .join(path),
            };
            if !target.exists() {
                broken.push(format!("{document}: {link}: no such file"));
            } else if let Some(anchor) = anchor
                && !anchors(&fs::read_to_string(&target).unwrap()).contains(anchor)
            {
                broken.push(format!("{document}: {link}: no such heading"));
            }
        }
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
    assert!(checked > 300, "only {checked} links were found");
}

/// Rust code blocks without a declaration, and blocks that show code of a using module,
/// are not analyzed. A block with a declaration is written as a crate of its own, two
/// modules deep so that `super::` and `super::super::` resolve (unless its comment says
/// it is `src/lib.rs`), and must be valid: no
/// declaration error and no conflict. What the rules then decide is not checked here.
#[test]
fn every_declaration_in_the_documents_is_valid() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("docs-declarations");
    let _ = fs::remove_dir_all(&scratch);
    let mut failed = vec![];
    let mut checked = 0;
    for (document, _) in documents() {
        let text = read(&document);
        // A braced macro call in a Rust block is a declaration, under the macro's own name
        // or one of the aliases the article on declarations imports.
        let declarations = (split(&text).1.into_iter())
            .filter(|(info, body)| info.starts_with("rust") && body.contains("! {"));
        for (index, (_, body)) in declarations.enumerate() {
            for (before, _) in body.match_indices("! {") {
                let name = body[..before]
                    .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .unwrap();
                if !["architecture", "arch", "rules"].contains(&name) {
                    failed.push(format!(
                        "{document}, declaration {index}: {name}! is no declaration"
                    ));
                }
            }
            let dir = scratch
                .join(document.replace(['/', '.'], "_"))
                .join(index.to_string());
            fs::create_dir_all(&dir).unwrap();
            let root = dir.join("lib.rs");
            // A block that says it is the crate root is the crate root.
            let source = if body.contains("// src/lib.rs") {
                body.clone()
            } else {
                format!("mod outer {{ mod inner {{\n{body}\n}} }}\n")
            };
            fs::write(&root, source).unwrap();
            let analysis = inspect(&root, &CfgOptions::default());
            checked += 1;
            if !analysis.valid {
                let errors: Vec<_> = analysis.errors.iter().map(|e| e.to_string()).collect();
                failed.push(format!(
                    "{document}, declaration {index}:\n{body}{errors:#?}"
                ));
            } else if (analysis.warnings.iter()).any(|w| w.code.name() == "no_declarations") {
                failed.push(format!("{document}, declaration {index}: not read\n{body}"));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert!(checked >= 60, "only {checked} declarations were found");
}
