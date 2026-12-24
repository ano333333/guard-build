use proc_macro2::Span;
use syn::{
    Ident, Token, braced,
    ext::IdentExt,
    parenthesized,
    parse::{ParseStream, Parser},
};

use crate::diagnostic::{Code, Diagnostic, Level, Location, Note};
use crate::explain::{Effect, RuleTrace};
use crate::model::{Action, Direction, Domain, Match, Operation, Scope, Side, Target};
use crate::path::{is_external, parent, within};
use crate::prelude::Prelude;
use crate::specificity::{Relation, Universe, compare, overlap_outside};

const ITEM_ALONE: &str = "item = ... stands alone in incoming(...): it cannot be combined with an \
                          item kind, a usage, deep or another item";

// The directions of a section header after its `outgoing` or `incoming`: the side
// itself, or one direction per scope listed in parentheses. Kinds and usages may stand
// side by side, and `deep` beside them in `incoming(...)`: `incoming(trait, implement)`,
// `incoming(deep, construct)`. `incoming(item = target)` stands alone;
// its range is returned as written, with the span of its first token, and resolved per
// owner by `Policy::resolve`.
fn directions(input: ParseStream, side: Side) -> syn::Result<(Vec<Direction>, Option<Span>)> {
    if !input.peek(syn::token::Paren) {
        return Ok((
            vec![Direction {
                side,
                scope: Scope::All,
            }],
            None,
        ));
    }
    let name = side.keyword();
    let args;
    parenthesized!(args in input);
    if args.is_empty() {
        return Err(args.error(format!("expected at least one {name} item kind or usage")));
    }
    let mut dirs: Vec<Direction> = vec![];
    while !args.is_empty() {
        let ident = args.call(Ident::parse_any)?;
        if ident == "item" && args.peek(Token![=]) {
            if side == Side::Outgoing {
                return Err(syn::Error::new(
                    ident.span(),
                    "item = ... requires incoming; an outgoing rule names the definition in \
                     its targets",
                ));
            }
            if !dirs.is_empty() {
                return Err(syn::Error::new(ident.span(), ITEM_ALONE));
            }
            args.parse::<Token![=]>()?;
            let span = args.span();
            let range = target(&args)?;
            if range.iter().any(Target::external) {
                return Err(syn::Error::new(
                    span,
                    "item names definitions inside the declaring module, not an external path",
                ));
            }
            if !args.is_empty() {
                args.parse::<Token![,]>()?;
            }
            if !args.is_empty() {
                return Err(syn::Error::new(args.span(), ITEM_ALONE));
            }
            let scope = Scope::Item(range);
            return Ok((vec![Direction { side, scope }], Some(span)));
        }
        let Some(scope) = Scope::parse(&ident.to_string()) else {
            return Err(syn::Error::new(
                ident.span(),
                format!("expected {}", Scope::expected()),
            ));
        };
        if scope == Scope::Deep && side == Side::Outgoing {
            return Err(syn::Error::new(
                ident.span(),
                "deep requires incoming; a reference is deep with respect to the module \
                 that declares incoming(deep)",
            ));
        }
        let what = match scope {
            Scope::Usage(_) => "usage",
            Scope::Deep => "deep",
            _ => "item kind",
        };
        let dir = Direction { side, scope };
        if dirs.contains(&dir) {
            return Err(syn::Error::new(
                ident.span(),
                format!("duplicate {name} {what}"),
            ));
        }
        dirs.push(dir);
        if !args.is_empty() {
            args.parse::<Token![,]>()?;
        }
    }
    Ok((dirs, None))
}

#[derive(Clone)]
pub struct Rule {
    pub directions: Vec<Direction>,
    pub operation: Operation,
    pub targets: Vec<Target>,
    /// Domains whose default this rule sets: those of `default(...)`, or the domains
    /// `allow_only` denies by default. Empty for every other rule.
    pub domains: Vec<Domain>,
    /// The operation name, such as `deny` or `default`.
    pub location: Location,
    /// The text of `reason = "..."`, shared by every target. Never decides anything.
    pub reason: Option<String>,
    /// Index into the analysis rule list, assigned after selector expansion.
    pub id: usize,
}

impl Rule {
    // None leaves the decision to another rule, a default or a parent module. Some means
    // a target matched the path.
    pub fn decide(&self, module: Option<&str>, item: &str) -> Option<bool> {
        let hit = self.matching(module, item).is_some();
        hit.then_some(!self.operation.denies())
    }

    /// The first target that matches the path, if any.
    pub fn matching(&self, module: Option<&str>, item: &str) -> Option<&Target> {
        self.targets.iter().find(|t| hits(t, module, item))
    }
}
#[derive(Clone)]
pub struct Policy {
    pub rules: Vec<Rule>,
    /// Every `acyclic(...)` of the section, in the order written. Each is a rule of its
    /// own, also one that repeats another.
    pub acyclic: Vec<Acyclic>,
    pub transitive: Vec<Rule>,
    /// The range of each `incoming(item = ...)` header of the section, also of one
    /// without rules.
    pub ranges: Vec<Range>,
}

/// The range of one `incoming(item = ...)` header.
#[derive(Clone)]
pub struct Range {
    /// As written until [`Policy::resolve`], then as in [`Scope::Item`].
    pub targets: Vec<Target>,
    /// The first token after `item =`.
    pub location: Location,
}

#[derive(Clone)]
pub struct Acyclic {
    /// The `acyclic` name.
    pub location: Location,
    /// The N of `depth = N`, at least 1: how many levels below the owner stay apart.
    /// None for `acyclic()`, which keeps every module apart.
    pub depth: Option<usize>,
    pub reason: Option<String>,
    /// Index into the analysis rule list, assigned after selector expansion.
    pub id: usize,
}

/// The opening delimiter of a token tree, to turn positions in the text between the
/// delimiters into positions in the file.
struct Origin<'a>(&'a Location);

impl Origin<'_> {
    // `line` starts at 1 and `column` at 0, as proc-macro2 counts them. The first line
    // of the text follows the delimiter; later lines start at the file's first column.
    fn position(&self, line: usize, column: usize) -> (usize, usize) {
        let shift = if line == 1 { self.0.column } else { 0 };
        (self.0.line + line - 1, shift + column + 1)
    }

    fn locate(&self, span: Span) -> Location {
        let (start, end) = (span.start(), span.end());
        let (line, column) = self.position(start.line, start.column);
        let (end_line, end_column) = self.position(end.line, end.column);
        Location {
            file: self.0.file.clone(),
            line,
            column,
            end_line,
            end_column,
        }
    }
}

// Match whole segments. ** can consume zero segments or retry at the next one. A pattern
// has no group: the parser expands `{...}` into one pattern per choice.
pub fn matches_path(pattern: &str, path: &str, exact: bool) -> bool {
    if !pattern.contains('*') {
        return pattern == path || (!exact && within(path, pattern));
    }
    let mut path = path.split("::").filter(|p| !p.is_empty()).peekable();
    let mut retry = None;
    let mut segments = pattern.split("::").filter(|p| !p.is_empty()).peekable();
    while let Some(part) = path.peek().copied() {
        match segments.peek().copied() {
            Some("**") => {
                segments.next();
                retry = Some((segments.clone(), path.clone()));
            }
            Some(s) if s == "*" || s == part => {
                segments.next();
                path.next();
            }
            None if !exact => return true,
            _ => {
                let Some((rest, mut remaining)) = retry.take() else {
                    return false;
                };
                remaining.next();
                path = remaining.clone();
                segments = rest.clone();
                retry = Some((rest, remaining));
            }
        }
    }
    segments.all(|s| s == "**")
}

/// A path with its `{...}` groups.
struct Paths {
    /// The path as written, without white space or trailing commas, such as
    /// `crate::{a,b::{c,d}}`.
    written: String,
    /// The paths the groups expand to, left to right and depth first, such as
    /// `crate::a`, `crate::b::c` and `crate::b::d`. Never empty, each distinct path once.
    expanded: Vec<String>,
}

// Where a path stands. `selector` is a `for(...)` glob, where a group may also start
// the path or have segments after it; a rule target ends at its group. `group` is set
// for a tree of a group, to whether a segment precedes the outermost group, which is
// what `self` in a group stands for. `root` is set after a leading `::`.
#[derive(Clone, Copy)]
struct Place {
    selector: bool,
    group: Option<bool>,
    root: bool,
}

// One path, or one tree of a group:
//
//   path  := segment ("::" segment)* ("::" group)?
//   group := "{" tree ("," tree)* ","? "}"
//   tree  := "self" | path
//
// with `*` and `**` as segments. A selector also takes `group ("::" path)?` wherever a
// segment goes.
fn paths(input: ParseStream, place: Place) -> syn::Result<Paths> {
    let mut written = if place.root {
        vec![String::new()]
    } else {
        vec![]
    };
    let mut expanded = vec![written.clone()];
    if place.group.is_some() && input.peek(Token![self]) {
        let name = input.parse::<Token![self]>()?;
        if place.group == Some(false) {
            return Err(syn::Error::new(
                name.span,
                "self in a group stands for the path before the group, and there is none",
            ));
        }
        if input.peek(Token![::]) {
            return Err(syn::Error::new(
                name.span,
                "self in a group stands alone; write the segments without self::",
            ));
        }
        return Ok(Paths {
            written: "self".to_owned(),
            expanded: vec![String::new()],
        });
    }
    let prefixed = input.peek(Token![crate]) || input.peek(Token![super]) || input.peek(Token![::]);
    if place.selector && (prefixed || input.peek(Token![self])) {
        // No module has such a name, so the glob would select nothing, and unnoticed
        // when another choice of a group selects something.
        return Err(input.error(
            "a for(...) selector is relative to the declaring module; \
             write it without crate, self, super or ::",
        ));
    }
    if place.group.is_some() && prefixed {
        return Err(input.error("crate, super and :: go before the group, not inside it"));
    }
    loop {
        if input.peek(syn::token::Brace) && (place.selector || !written.is_empty()) {
            let trees;
            braced!(trees in input);
            if trees.is_empty() {
                return Err(trees.error("expected at least one path in the group"));
            }
            let before =
                place.group.unwrap_or(false) || written.iter().any(|part| !part.is_empty());
            let (mut texts, mut tails) = (vec![], vec![]);
            while !trees.is_empty() {
                let tree = paths(
                    &trees,
                    Place {
                        selector: place.selector,
                        group: Some(before),
                        root: false,
                    },
                )?;
                texts.push(tree.written);
                tails.extend(tree.expanded);
                if !trees.is_empty() {
                    trees.parse::<Token![,]>()?;
                }
            }
            written.push(format!("{{{}}}", texts.join(",")));
            // Each distinct path once, at its first place: repeated choices must not
            // multiply through the groups that follow.
            let mut seen = std::collections::HashSet::new();
            expanded = expanded
                .iter()
                .flat_map(|head| {
                    tails.iter().map(|tail| {
                        let mut path = head.clone();
                        // The tail of `self` is empty.
                        path.extend((!tail.is_empty()).then(|| tail.clone()));
                        path
                    })
                })
                .filter(|path| seen.insert(path.join("::")))
                .collect();
            if !place.selector {
                if input.peek(Token![::]) {
                    return Err(input.error("a group ends its path; nothing can follow it"));
                }
                break;
            }
        } else {
            let segment = if input.peek(Token![*]) {
                input.parse::<Token![*]>()?;
                if input.peek(Token![*]) {
                    input.parse::<Token![*]>()?;
                    "**".to_owned()
                } else {
                    "*".to_owned()
                }
            } else {
                // A raw identifier names what it names without `r#`: `r#type` is the
                // module `type`, as the paths of modules and definitions spell it.
                input.call(Ident::parse_any)?.unraw().to_string()
            };
            for path in &mut expanded {
                path.push(segment.clone());
            }
            written.push(segment);
        }
        if !input.peek(Token![::]) {
            break;
        }
        input.parse::<Token![::]>()?;
    }
    Ok(Paths {
        written: written.join("::"),
        expanded: expanded.iter().map(|path| path.join("::")).collect(),
    })
}

// A rule target path: it starts with `crate`, `self`, `super` or `::`, and a group, if
// any, ends it.
fn pattern(input: ParseStream) -> syn::Result<Vec<String>> {
    let root = input.peek(Token![::]);
    if root {
        input.parse::<Token![::]>()?;
    } else if !(input.peek(Token![crate]) || input.peek(Token![self]) || input.peek(Token![super]))
    {
        return Err(input.error("expected crate::, self::, super:: or ::"));
    }
    let place = Place {
        selector: false,
        group: None,
        root,
    };
    Ok(paths(input, place)?.expanded)
}

// The relative glob of `for(...)`.
fn selector(input: ParseStream) -> syn::Result<Paths> {
    let place = Place {
        selector: true,
        group: None,
        root: false,
    };
    let mut paths = paths(input, place)?;
    let mut distinct = vec![];
    for path in paths.expanded {
        if !distinct.contains(&path) {
            distinct.push(path);
        }
    }
    paths.expanded = distinct;
    Ok(paths)
}

fn at_reason(input: ParseStream) -> bool {
    input.peek(Ident)
        && input
            .fork()
            .parse::<Ident>()
            .is_ok_and(|name| name == "reason")
}

// `reason = "..."` where an argument may start: a plain or raw string literal that is not
// empty, as the last argument, with an optional comma after it. None, with nothing
// consumed, when the argument is not named `reason`; no target is, since each starts
// with `crate`, `self`, `super`, `::`, `exact(` or `direct(`.
fn reason(input: ParseStream) -> syn::Result<Option<String>> {
    if !at_reason(input) {
        return Ok(None);
    }
    let name: Ident = input.parse()?;
    let value = reason_value(input)?;
    if !input.is_empty() {
        input.parse::<Token![,]>()?;
    }
    if at_reason(input) {
        return Err(syn::Error::new(input.span(), "duplicate reason"));
    }
    if !input.is_empty() {
        return Err(syn::Error::new(
            name.span(),
            "reason must be the last argument",
        ));
    }
    Ok(Some(value))
}

// The `= "..."` after the name `reason`.
fn reason_value(input: ParseStream) -> syn::Result<String> {
    input.parse::<Token![=]>()?;
    let text: syn::LitStr = input.parse()?;
    if !text.suffix().is_empty() {
        return Err(syn::Error::new(text.span(), "expected string literal"));
    }
    // rustc reads a line break written as CR LF in the source as LF. syn does so for a
    // plain string but keeps the CR of a raw one.
    let mut value = text.value();
    if text.token().to_string().starts_with('r') {
        value = value.replace("\r\n", "\n");
    }
    if value.is_empty() {
        return Err(syn::Error::new(text.span(), "reason must not be empty"));
    }
    Ok(value)
}

// The arguments of `acyclic(...)`: `depth = N` and `reason = "..."`, each at most once,
// in either order, with an optional comma at the end. Unlike in the other operations
// the reason need not be last, since both arguments are named. N is an integer literal
// of 1 or more without a suffix.
fn acyclic_arguments(input: ParseStream) -> syn::Result<(Option<usize>, Option<String>)> {
    const DEPTH: &str = "depth takes an integer literal of 1 or more";
    let (mut depth, mut why) = (None, None);
    while !input.is_empty() {
        let name = (input.fork().parse::<Ident>().ok())
            .filter(|name| name == "depth" || name == "reason")
            .ok_or_else(|| input.error("acyclic takes only depth = N and reason = \"...\""))?;
        input.parse::<Ident>()?;
        if name == "depth" {
            if depth.is_some() {
                return Err(syn::Error::new(name.span(), "duplicate depth"));
            }
            input.parse::<Token![=]>()?;
            let at = input.span();
            let literal: syn::LitInt = input.parse().map_err(|_| syn::Error::new(at, DEPTH))?;
            let value = (literal.base10_parse::<usize>().ok())
                .filter(|&n| n >= 1 && literal.suffix().is_empty())
                .ok_or_else(|| syn::Error::new(literal.span(), DEPTH))?;
            depth = Some(value);
        } else {
            if why.is_some() {
                return Err(syn::Error::new(name.span(), "duplicate reason"));
            }
            why = Some(reason_value(input)?);
        }
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
    }
    Ok((depth, why))
}

// One written target: a path, `exact(path)` or `direct(path)`. A group makes it several
// targets, each with the mode of the wrapper the group is inside.
fn target(input: ParseStream) -> syn::Result<Vec<Target>> {
    let wrapper =
        input
            .fork()
            .parse::<Ident>()
            .ok()
            .and_then(|name| match name.to_string().as_str() {
                "exact" => Some(Match::Exact),
                "direct" => Some(Match::Direct),
                _ => None,
            });
    let (mode, paths) = if let Some(mode) = wrapper {
        let name = input.parse::<Ident>()?;
        let inner;
        parenthesized!(inner in input);
        let paths = pattern(&inner)?;
        if !inner.is_empty() {
            return Err(inner.error("expected one path"));
        }
        // An external path starts with `::`, which no group can hide.
        if mode == Match::Direct && paths.iter().any(|path| is_external(path)) {
            return Err(syn::Error::new(
                name.span(),
                "direct(...) requires a local path; the modules of an external crate are not read",
            ));
        }
        (mode, paths)
    } else {
        (Match::Subtree, pattern(input)?)
    };
    Ok(paths
        .into_iter()
        .map(|path| Target { path, mode })
        .collect())
}

// default(allow|deny) covers every domain of the direction, and
// default(local|external, allow|deny) one. incoming has no external domain. Either takes
// a reason after the action.
fn default(
    input: ParseStream,
    direction: &Direction,
) -> syn::Result<(Action, Vec<Domain>, Option<String>)> {
    let outgoing = *direction == Direction::OUTGOING;
    const USAGE: &str = "expected default(allow|deny) or default(local|external, allow|deny), \
                         each with an optional reason = \"...\" at the end";
    if input.is_empty() || at_reason(input) {
        return Err(input.error(USAGE));
    }
    let first: Ident = input.parse()?;
    let mut why = None;
    let mut second = None;
    if !input.is_empty() {
        input.parse::<Token![,]>()?;
        why = reason(input)?;
        if why.is_none() {
            second = Some(input.parse::<Ident>()?);
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
                why = reason(input)?;
                if why.is_none() {
                    return Err(input.error(USAGE));
                }
            }
        }
    }
    let (domain, action) = match second {
        Some(action) => (Some(first), action),
        None => (None, first),
    };
    let Some(action) = Action::parse(&action.to_string()) else {
        return Err(syn::Error::new(action.span(), "expected allow or deny"));
    };
    let domains = match domain.as_ref().map(|d| (d, d.to_string())) {
        None if outgoing => vec![Domain::Local, Domain::External],
        None => vec![Domain::Local],
        Some((_, d)) if d == "local" => vec![Domain::Local],
        Some((_, d)) if d == "external" && outgoing => vec![Domain::External],
        Some((span, d)) if d == "external" && direction.side == Side::Outgoing => {
            let noun = direction.scope.noun();
            return Err(syn::Error::new(
                span.span(),
                format!(
                    "default(external, ...) requires outgoing without {noun}s; \
                     outgoing({noun}) rules match only definitions of this crate"
                ),
            ));
        }
        Some((span, d)) if d == "external" => {
            return Err(syn::Error::new(
                span.span(),
                "default(external, ...) requires outgoing; incoming rules match local modules only",
            ));
        }
        Some((span, _)) => {
            return Err(syn::Error::new(span.span(), "expected local or external"));
        }
    };
    Ok((action, domains, why))
}

/// One plain or `for(...)` section of a declaration.
pub struct Section {
    /// The relative glob of `for(...)`, if any, as written but without white space or
    /// trailing commas.
    pub selector: Option<String>,
    /// The globs the groups of the selector expand to, each distinct one once. A module
    /// is selected when any of them matches. Empty for a plain section.
    pub selectors: Vec<String>,
    /// The `for` keyword, or the first token of a plain section.
    pub location: Location,
    pub policy: Policy,
}

pub struct Declaration(pub Vec<Section>);

impl Declaration {
    /// Parse a token tree as written, delimiters included, whose opening delimiter is at
    /// `open`. An error comes with the location of the token it is about:
    ///
    /// - a rule that does not parse: the offending token, or the closing delimiter of
    ///   the invocation when the input ends too early;
    /// - text that is no Rust token (a full-width `；`, a stray quote or backslash): the
    ///   character where lexing stopped. For a delimiter closed by the wrong one that is
    ///   the closer, and for a delimiter or string that is never closed, where it opens.
    ///   Should proc-macro2 ever report the end of the text, which says nothing about
    ///   the cause, the error is located at the opening delimiter of the invocation.
    pub fn parse(tokens: &str, open: &Location) -> Result<Self, (Location, String)> {
        let origin = Origin(open);
        let inner = &tokens[1..tokens.len() - 1];
        // Where the text ends: the closing delimiter, in proc-macro2's line and column.
        let end = (
            inner.matches('\n').count() + 1,
            inner
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count(),
        );
        let one = |line: usize, column: usize| {
            let (line, column) = origin.position(line, column);
            Location {
                file: open.file.clone(),
                line,
                column,
                end_line: line,
                end_column: column + 1,
            }
        };
        let stream = inner.parse::<proc_macro2::TokenStream>().map_err(|e| {
            let at = e.span().start();
            let location = if (at.line, at.column) < end {
                one(at.line, at.column)
            } else {
                open.clone()
            };
            (location, e.to_string())
        })?;
        (|input: ParseStream| declaration(input, &origin))
            .parse2(stream)
            .map_err(|e| {
                let span = e.span();
                // syn reports the end of the whole input at an empty span.
                let location = if span.start() == span.end() {
                    one(end.0, end.1)
                } else {
                    origin.locate(span)
                };
                (location, e.to_string())
            })
    }
}

fn declaration(input: ParseStream, origin: &Origin) -> syn::Result<Declaration> {
    let mut sections = vec![];
    while !input.is_empty() {
        if input.peek(Token![for]) {
            let keyword = input.parse::<Token![for]>()?;
            let args;
            parenthesized!(args in input);
            let Paths { written, expanded } = selector(&args)?;
            if !args.is_empty() {
                return Err(args.error("expected one relative glob"));
            }
            let body;
            braced!(body in input);
            sections.push(Section {
                selector: Some(written),
                selectors: expanded,
                location: origin.locate(keyword.span),
                policy: policy(&body, origin)?,
            });
            if !body.is_empty() {
                return Err(body.error("nested for is not supported"));
            }
        } else {
            sections.push(Section {
                selector: None,
                selectors: vec![],
                location: origin.locate(input.span()),
                policy: policy(input, origin)?,
            });
        }
    }
    Ok(Declaration(sections))
}

/// Whether one of the relative `globs` of a `for(...)` in `owner` selects `candidate`.
pub fn selects(owner: &str, candidate: &str, globs: &[String]) -> bool {
    within(candidate, owner) && {
        let relative = candidate[owner.len()..].trim_start_matches("::");
        globs.iter().any(|glob| matches_path(glob, relative, true))
    }
}

impl Rule {
    /// The targets of an allow(...) that no checked path matched, as `matched` says.
    pub fn unused_allow(&self, matched: &[bool]) -> Option<String> {
        (matches!(self.operation, Operation::Allow) && !matched[self.id]).then(|| {
            self.targets
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        })
    }
}

// Resolve `self` and `super` of a local target path from `owner`.
pub(crate) fn absolute(path: &mut String, owner: &str) -> Result<(), String> {
    let mut parts = path.split("::").peekable();
    if !matches!(parts.peek(), Some(&"self" | &"super")) {
        return Ok(());
    }
    let mut base = owner;
    if parts.peek() == Some(&"self") {
        parts.next();
    }
    while parts.peek() == Some(&"super") {
        base = parent(base).ok_or_else(|| "super above crate root".to_owned())?;
        parts.next();
    }
    *path = std::iter::once(base)
        .chain(parts)
        .collect::<Vec<_>>()
        .join("::");
    Ok(())
}

// The range of `incoming(item = ...)` as [`Scope::Item`] holds it: absolute, sorted,
// each distinct target once. Every target must lie in the owner's subtree: the segments
// before its first `*` or `**`, which every path it matches starts with, name the owner
// or something below it.
fn range(written: &[Target], owner: &str) -> Result<Vec<Target>, String> {
    let mut range = written.to_vec();
    for target in &mut range {
        absolute(&mut target.path, owner)?;
        let fixed: Vec<_> = (target.path.split("::"))
            .take_while(|part| !part.contains('*'))
            .collect();
        if !within(&fixed.join("::"), owner) {
            return Err(format!(
                "item names definitions inside the declaring module: {target} is outside {owner}"
            ));
        }
    }
    range.sort();
    range.dedup();
    Ok(range)
}

impl Policy {
    /// Make every target absolute: resolve `self` and `super` from `owner`, and read the
    /// former root path `::println` of a std macro as its std path `::std::println`.
    /// The range of an `incoming(item = ...)` is resolved the same way, sorted and
    /// checked to lie inside `owner`.
    ///
    /// An error comes with the location of the rule whose target does not resolve, or
    /// of the range that does not resolve or leaves the owner's subtree.
    pub fn resolve(&mut self, owner: &str, prelude: Prelude) -> Result<(), (Location, String)> {
        for Range { targets, location } in &mut self.ranges {
            *targets = range(targets, owner).map_err(|e| (location.clone(), e))?;
        }
        for Rule {
            directions,
            targets,
            location,
            ..
        } in self.rules.iter_mut().chain(&mut self.transitive)
        {
            // The headers above already passed, so this cannot fail.
            for direction in directions {
                if let Scope::Item(targets) = &mut direction.scope {
                    *targets = range(targets, owner).map_err(|e| (location.clone(), e))?;
                }
            }
            for target in targets.iter_mut() {
                if let Some((path, mode)) = prelude.macro_alias(&target.path, target.mode) {
                    *target = Target { path, mode };
                    continue;
                }
                absolute(&mut target.path, owner).map_err(|e| (location.clone(), e))?;
            }
            // Two spellings of one target, such as `self::a` and `crate::m::a` in
            // `crate::m`, are one target.
            let mut distinct: Vec<Target> = vec![];
            targets.retain(|target| {
                let new = !distinct.contains(target);
                if new {
                    distinct.push(target.clone());
                }
                new
            });
        }
        Ok(())
    }
}

fn policy(input: ParseStream, origin: &Origin) -> syn::Result<Policy> {
    let mut rules = vec![];
    let mut acyclic = vec![];
    let mut transitive = vec![];
    let mut ranges = vec![];
    while !input.is_empty() && !input.peek(Token![for]) {
        let name: Ident = input.parse()?;
        if name == "acyclic" {
            let args;
            parenthesized!(args in input);
            let (depth, reason) = acyclic_arguments(&args)?;
            input.parse::<Token![;]>()?;
            acyclic.push(Acyclic {
                location: origin.locate(name.span()),
                depth,
                reason,
                id: 0,
            });
            continue;
        }
        let (directions, range) = match name.to_string().as_str() {
            "outgoing" => directions(input, Side::Outgoing)?,
            "incoming" => directions(input, Side::Incoming)?,
            // Point at the unknown name, not at the token after it.
            _ => {
                return Err(syn::Error::new(
                    name.span(),
                    "expected acyclic(), outgoing or incoming",
                ));
            }
        };
        // Every direction of a section has the side of the first, and a scope when the
        // first has one. Messages name the first scope.
        let first = &directions[0];
        if let (Scope::Item(targets), Some(span)) = (&first.scope, range) {
            ranges.push(Range {
                targets: targets.clone(),
                location: origin.locate(span),
            });
        }
        let outgoing = first.side == Side::Outgoing;
        // External paths have no kind, item or usage: only the unscoped outgoing
        // direction matches them and has an external domain.
        let external = *first == Direction::OUTGOING;
        let body;
        braced!(body in input);
        while !body.is_empty() {
            let operation: Ident = body.parse()?;
            let location = origin.locate(operation.span());
            if operation == "default" {
                let args;
                parenthesized!(args in body);
                let (action, domains, reason) = default(&args, first)?;
                body.parse::<Token![;]>()?;
                rules.push(Rule {
                    directions: directions.clone(),
                    operation: Operation::Default(action),
                    targets: vec![],
                    domains,
                    location,
                    reason,
                    id: 0,
                });
                continue;
            }
            let operation = match operation.to_string().as_str() {
                "allow_only" => Operation::AllowOnly,
                "allow" => Operation::Allow,
                "expect" => Operation::Expect,
                "deny" => Operation::Deny,
                "forbid" => Operation::Forbid,
                "deny_transitive" if *first == Direction::OUTGOING => Operation::DenyTransitive,
                "deny_transitive" if outgoing => {
                    let noun = first.scope.noun();
                    return Err(syn::Error::new(
                        operation.span(),
                        format!(
                            "deny_transitive requires outgoing without {noun}s; a path \
                             through modules has no {noun}"
                        ),
                    ));
                }
                "deny_transitive" => {
                    return Err(syn::Error::new(
                        operation.span(),
                        "deny_transitive requires outgoing",
                    ));
                }
                _ => {
                    return Err(syn::Error::new(
                        operation.span(),
                        "expected allow, allow_only, deny, deny_transitive, expect, forbid or default",
                    ));
                }
            };
            let args;
            parenthesized!(args in body);
            // Each target with the span of its first token, for errors about one target.
            // The targets end at the list's end or at the reason, which closes the list.
            let (mut spans, mut targets) = (vec![], vec![]);
            let mut why = None;
            while !args.is_empty() {
                why = reason(&args)?;
                if why.is_some() {
                    break;
                }
                // A group gives several targets with the span of the one written. A
                // target the rule already has is dropped.
                let span = args.span();
                for target in target(&args)? {
                    if !outgoing && target.mode == Match::Direct {
                        return Err(syn::Error::new(
                            span,
                            "direct(...) requires outgoing; an incoming target is the using \
                             module, not a definition",
                        ));
                    }
                    if !targets.contains(&target) {
                        spans.push(span);
                        targets.push(target);
                    }
                }
                if !args.is_empty() {
                    args.parse::<Token![,]>()?;
                }
            }
            if operation == Operation::Forbid && targets.is_empty() {
                return Err(args.error("forbid requires at least one path"));
            }
            // An exception for nothing expects nothing.
            if operation == Operation::Expect && targets.is_empty() {
                return Err(args.error("expect requires at least one path"));
            }
            body.parse::<Token![;]>()?;
            // allow_only denies by default in each domain its targets name, and
            // allow_only() in every domain, like default(deny). incoming and
            // outgoing(kind) have no external domain.
            let mut domains = vec![];
            if operation == Operation::AllowOnly {
                if targets.is_empty() || targets.iter().any(|t| !t.external()) {
                    domains.push(Domain::Local);
                }
                if external && (targets.is_empty() || targets.iter().any(Target::external)) {
                    domains.push(Domain::External);
                }
            }
            let destination = if operation == Operation::DenyTransitive {
                const LOCAL: &str = "deny_transitive requires local crate paths";
                if targets.is_empty() {
                    return Err(args.error(LOCAL));
                }
                if let Some(index) = targets.iter().position(Target::external) {
                    return Err(syn::Error::new(spans[index], LOCAL));
                }
                &mut transitive
            } else {
                &mut rules
            };
            destination.push(Rule {
                directions: directions.clone(),
                operation,
                targets,
                domains,
                location,
                reason: why,
                id: 0,
            });
        }
    }
    Ok(Policy {
        rules,
        acyclic,
        transitive,
        ranges,
    })
}

/// Whether the target matches `item`. `module` is the local module that defines the
/// item, or None for an external path; for an incoming rule the using module is both.
///
/// - `P` matches the path and everything below it;
/// - `exact(P)` matches the path alone;
/// - `direct(P)` matches what a module matching `P` exactly defines itself: its
///   definitions with their associated items and variants (whose defining module it is),
///   but not the module, its child modules or anything defined in them.
pub fn hits(target: &Target, module: Option<&str>, item: &str) -> bool {
    let Target { path, mode } = target;
    target.external() == is_external(item)
        && match mode {
            Match::Subtree => matches_path(path, item, false),
            Match::Exact => matches_path(path, item, true),
            Match::Direct => {
                module.is_some_and(|module| item != module && matches_path(path, module, true))
            }
        }
}

struct Denial {
    target: Target,
    rule: usize,
    location: Location,
    /// The narrower targets of the layer's allow, allow_only and expect rules.
    exceptions: Vec<Exception>,
}

/// A target of an allow, allow_only or expect that is narrower than a deny of its layer
/// and so lifts it for the paths it matches.
struct Exception {
    target: Target,
    /// Whether an expect names it.
    expect: bool,
    rule: usize,
}

/// Whether a check counts the `expect(...)` rules. Without them it tells what the
/// verdict would be had no exception been written, which is how an expect is found
/// to be needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expects {
    Kept,
    Removed,
}

/// The rule that decided one layer.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub rule: usize,
    /// The rule whose reason explains the decision: `rule` itself, or, for a default
    /// that several rules of the layer declare, the first of them with a reason.
    pub explained_by: usize,
}

impl Hit {
    fn of(rule: usize) -> Self {
        Self {
            rule,
            explained_by: rule,
        }
    }
}

/// A verdict with the ids of the rules that matched the path while reaching it. A
/// matched rule need not be the deciding one, and an id may repeat.
#[derive(Debug)]
pub struct Decision<V> {
    pub verdict: V,
    pub matched: Vec<usize>,
}

// Compile once per module and direction, including scopes with no actual references.
// A layer owns copies of its rules, so the analysis can keep it after compiling.
#[derive(Default)]
pub struct Layer {
    positive: Vec<Rule>,
    negative: Vec<Denial>,
    /// forbid(...) targets with their rule id and location, kept apart so no allow or
    /// default can lift them.
    forbidden: Vec<(Target, usize, Location)>,
    /// The default of each domain with the first rule that declares it and the id for
    /// [`Hit::explained_by`].
    defaults: Vec<(Domain, Action, Rule, usize)>,
}

// How a rule is spelled in diagnostics, such as allow_only(crate::a) or default(local, deny).
fn spelling(rule: &Rule) -> String {
    crate::model::call(rule.operation, &rule.domains, &rule.targets)
}

// One target of a rule, such as allow(exact(crate::a)).
fn spelling_of(rule: &Rule, target: &Target) -> String {
    crate::model::call(rule.operation, &rule.domains, [target])
}

/// One of the two rules of a conflict, as the message spells it.
struct Party<'a> {
    rule: usize,
    spelling: String,
    location: &'a Location,
}

// `message` names both rules with their `file:line`. The diagnostic is located at the
// first and has a note for each.
fn conflict(dir: &Direction, message: String, first: Party, second: Party) -> Diagnostic {
    let note = |side: &Party| {
        Note::rule(
            format!("{} {}", dir.keyword(), side.spelling),
            side.location,
        )
    };
    Diagnostic {
        level: Level::Error,
        code: Code::Conflict,
        message,
        location: Some(first.location.clone()),
        rule: Some(first.rule),
        notes: vec![note(&first), note(&second)],
    }
}

impl Layer {
    /// `universe` holds the modules and definitions of the crate, which decide how a
    /// `direct(...)` target compares with another target.
    pub fn compile(
        owner: &str,
        dir: &Direction,
        blocks: &[Policy],
        universe: Universe,
        errors: &mut Vec<Diagnostic>,
    ) -> Self {
        let mut layer = Self::default();
        for block in blocks {
            for rule in block.rules.iter().filter(|r| r.directions.contains(dir)) {
                // Equal defaults merge, so allow_only rules form a union in any order.
                if let Some(action) = rule.operation.default_action() {
                    for &domain in &rule.domains {
                        match layer.defaults.iter_mut().find(|d| d.0 == domain) {
                            Some((_, other, first, _)) if *other != action => {
                                let first = &*first;
                                let sides = [first, rule].map(|r| Party {
                                    rule: r.id,
                                    spelling: spelling(r),
                                    location: &r.location,
                                });
                                let [first, second] = sides;
                                errors.push(conflict(
                                    dir,
                                    format!(
                                        "{owner} {}: conflicting defaults for {} paths: \
                                         {} at {} and {} at {}",
                                        dir.keyword(),
                                        domain.keyword(),
                                        first.spelling,
                                        first.location,
                                        second.spelling,
                                        second.location,
                                    ),
                                    first,
                                    second,
                                ))
                            }
                            // The same default again: its reason counts when no
                            // earlier rule gave one.
                            Some((_, _, first, explained_by)) => {
                                if first.reason.is_none()
                                    && *explained_by == first.id
                                    && rule.reason.is_some()
                                {
                                    *explained_by = rule.id;
                                }
                            }
                            None => layer.defaults.push((domain, action, rule.clone(), rule.id)),
                        }
                    }
                }
                match rule.operation {
                    // Graph constraints live outside the layers.
                    Operation::Default(_) | Operation::DenyTransitive | Operation::Acyclic => {}
                    Operation::Deny => {
                        for target in &rule.targets {
                            layer.negative.push(Denial {
                                target: target.clone(),
                                rule: rule.id,
                                location: rule.location.clone(),
                                exceptions: vec![],
                            });
                        }
                    }
                    Operation::Forbid => {
                        for target in &rule.targets {
                            layer
                                .forbidden
                                .push((target.clone(), rule.id, rule.location.clone()));
                        }
                    }
                    Operation::Allow | Operation::AllowOnly | Operation::Expect => {
                        layer.positive.push(rule.clone())
                    }
                }
            }
        }
        for deny in &mut layer.negative {
            for rule in &layer.positive {
                for allow in &rule.targets {
                    match compare(allow, &deny.target, universe) {
                        Relation::Narrower => deny.exceptions.push(Exception {
                            target: allow.clone(),
                            expect: rule.operation == Operation::Expect,
                            rule: rule.id,
                        }),
                        Relation::Ambiguous {
                            equivalent,
                            witness,
                        } => {
                            let kind = if equivalent {
                                "equivalent"
                            } else {
                                "incomparable"
                            };
                            let first = Party {
                                rule: rule.id,
                                spelling: spelling_of(rule, allow),
                                location: &rule.location,
                            };
                            let second = Party {
                                rule: deny.rule,
                                spelling: format!("deny({})", deny.target),
                                location: &deny.location,
                            };
                            errors.push(conflict(
                                dir,
                                format!(
                                    "{owner} {}: ambiguous architecture rules ({kind}): \
                                     {} at {} and {} at {}; overlapping path: {witness}",
                                    dir.keyword(),
                                    first.spelling,
                                    first.location,
                                    second.spelling,
                                    second.location,
                                ),
                                first,
                                second,
                            ));
                        }
                        Relation::Disjoint | Relation::Broader => {}
                    }
                }
            }
        }
        layer
    }

    /// Report each allow, allow_only and expect of this layer that `ancestor`, the owner or one of its ancestors,
    /// forbids for some path outside the ancestor's subtree, where its forbid applies.
    /// Two targets without `direct` overlap when their patterns share such a path,
    /// whether or not anything has it. With a `direct` target on either side they
    /// overlap when both match a definition of `universe` made outside the subtree.
    pub fn check_forbidden(
        &self,
        owner: &str,
        dir: &Direction,
        ancestor: (&str, &Layer),
        universe: Universe,
        errors: &mut Vec<Diagnostic>,
    ) {
        let (at, other) = ancestor;
        for rule in &self.positive {
            for allow in &rule.targets {
                for (forbid, forbid_rule, forbid_location) in &other.forbidden {
                    if let Some(path) = overlap_outside(allow, forbid, at, universe) {
                        let first = Party {
                            rule: rule.id,
                            spelling: spelling_of(rule, allow),
                            location: &rule.location,
                        };
                        let second = Party {
                            rule: *forbid_rule,
                            spelling: format!("forbid({forbid})"),
                            location: forbid_location,
                        };
                        errors.push(conflict(
                            dir,
                            format!(
                                "{owner} {}: {} at {} overlaps {} of {at} at {}, which \
                                 cannot be overridden; forbidden path: {path}",
                                dir.keyword(),
                                first.spelling,
                                first.location,
                                second.spelling,
                                second.location,
                            ),
                            first,
                            second,
                        ));
                    }
                }
            }
        }
    }

    /// The first forbid of this layer the path matches. Every matching one is reported
    /// as matched.
    ///
    /// With `trace`, each matching forbid is also written there once, with the first of
    /// its targets that matches, in the order visited: the first with
    /// [`Effect::Forbids`], the others with [`Effect::MatchedOnly`].
    pub fn forbid(
        &self,
        module: Option<&str>,
        item: &str,
        mut trace: Option<&mut Vec<RuleTrace>>,
    ) -> Decision<Option<Hit>> {
        let mut found = None;
        let mut matched = vec![];
        for (target, rule, _) in &self.forbidden {
            if hits(target, module, item) {
                matched.push(*rule);
                // `trace` holds this layer's forbids only: `forbid` is asked first.
                if let Some(trace) = trace.as_deref_mut()
                    && trace.iter().all(|seen| seen.rule != *rule)
                {
                    trace.push(RuleTrace {
                        rule: *rule,
                        target: Some(target.clone()),
                        effect: match found {
                            None => Effect::Forbids,
                            Some(_) => Effect::MatchedOnly,
                        },
                    });
                }
                found.get_or_insert(Hit::of(*rule));
            }
        }
        Decision {
            verdict: found,
            matched,
        }
    }

    /// Every allow, allow_only, expect and deny whose target matches the path is reported
    /// as matched, including a deny lifted by a narrower allow. A default never is.
    /// With [`Expects::Removed`] the layer decides as if it had no expect: none
    /// allows, lifts a deny or is reported as matched.
    ///
    /// With `trace`, what each matching rule did is also written there: the allows,
    /// allow_onlys and expects in declaration order, then the denies, then the default
    /// when it decides. A rule is written once: a deny with several matching targets
    /// with the first that no allow lifts, else with the first lifted one. The verdict
    /// is made from the same values either way.
    pub fn decide(
        &self,
        module: Option<&str>,
        item: &str,
        expects: Expects,
        trace: Option<&mut Vec<RuleTrace>>,
    ) -> Decision<Option<Result<Hit, Hit>>> {
        let kept = |expect: bool| !expect || expects == Expects::Kept;
        let tracing = trace.is_some();
        let mut allowed = None;
        let mut matched = vec![];
        // The matching allows and denies with the target that matched: (rule, target,
        // the rule that lifted a deny). Filled only when tracing.
        let (mut allows, mut denies) = (vec![], vec![]);
        // Visit every rule so each matching one is reported, not only the deciding one.
        for rule in &self.positive {
            if kept(rule.operation == Operation::Expect)
                && let Some(target) = rule.matching(module, item)
            {
                matched.push(rule.id);
                allowed.get_or_insert(Hit::of(rule.id));
                if tracing {
                    allows.push((rule.id, target));
                }
            }
        }
        let mut denied = None;
        for deny in &self.negative {
            if hits(&deny.target, module, item) {
                matched.push(deny.rule);
                let lifted = (deny.exceptions.iter())
                    .find(|e| kept(e.expect) && hits(&e.target, module, item));
                if lifted.is_none() {
                    denied.get_or_insert(Hit::of(deny.rule));
                }
                if tracing {
                    denies.push((deny.rule, &deny.target, lifted.map(|e| e.rule)));
                }
            }
        }
        // Explicit rules first, then the default of the path's domain, else the parent.
        let fallback = || {
            let domain = Domain::of(item);
            let (_, action, rule, explained_by) = self.defaults.iter().find(|d| d.0 == domain)?;
            let hit = Hit {
                rule: rule.id,
                explained_by: *explained_by,
            };
            Some(match *action {
                Action::Allow => Ok(hit),
                Action::Deny => Err(hit),
            })
        };
        let explicit = denied.map(Err).or(allowed.map(Ok));
        let verdict = explicit.or_else(fallback);
        if let Some(trace) = trace {
            // A deny that is not lifted beats every allow: the layer compiled only
            // because each allow that overlaps it is broader. Of several rules that
            // could decide, the first does.
            for (index, (rule, target)) in allows.into_iter().enumerate() {
                trace.push(RuleTrace {
                    rule,
                    target: Some(target.clone()),
                    effect: match denied {
                        Some(deny) => Effect::Overridden { by: deny.rule },
                        None if index == 0 => Effect::Decided,
                        None => Effect::MatchedOnly,
                    },
                });
            }
            // One entry per deny: of its matching targets, one that is not lifted counts.
            let mut merged: Vec<(usize, &Target, Option<usize>)> = vec![];
            for found in denies {
                match merged.iter_mut().find(|seen| seen.0 == found.0) {
                    Some(seen) if seen.2.is_some() && found.2.is_none() => *seen = found,
                    Some(_) => {}
                    None => merged.push(found),
                }
            }
            // The deny that decides is the first with a target no allow lifts.
            let mut first = true;
            for (rule, target, lifted) in merged {
                trace.push(RuleTrace {
                    rule,
                    target: Some(target.clone()),
                    effect: match lifted {
                        Some(by) => Effect::Lifted { by },
                        None if std::mem::take(&mut first) => Effect::Decided,
                        None => Effect::MatchedOnly,
                    },
                });
            }
            if let (None, Some(Ok(hit) | Err(hit))) = (explicit, verdict) {
                trace.push(RuleTrace {
                    rule: hit.rule,
                    target: None,
                    effect: Effect::DefaultUsed,
                });
            }
        }
        Decision { verdict, matched }
    }
}
#[cfg(test)]
mod tests {
    use super::{Declaration, Direction, Domain, Location, Match, Scope, Side, Target};

    fn open() -> Location {
        Location {
            file: "lib.rs".into(),
            line: 3,
            column: 19,
            end_line: 3,
            end_column: 20,
        }
    }

    // Parse the text between the braces of an invocation opened at lib.rs:3:19.
    fn parse(body: &str) -> Result<Declaration, (Location, String)> {
        Declaration::parse(&format!("{{{body}}}"), &open())
    }

    #[test]
    fn parse_item_ranges() {
        for declaration in [
            "incoming(item = self::A) {}",
            "incoming(item = self::A,) {}",
            "incoming(item = self::User::{new, delete}) { allow_only(crate::f); }",
            "incoming(item = exact(self::A)) { deny(crate::a); forbid(crate::b); \
             default(local, deny); allow(crate::c, reason = \"x\"); }",
            "incoming(item = direct(self)) {}",
            "incoming(item = self::*::Id) {}",
            "incoming(item = crate::a::**) { allow_only(); }",
        ] {
            assert!(parse(declaration).is_ok(), "{declaration}");
        }
        // The range is kept as written until an owner resolves it.
        let Declaration(sections) = parse(
            "incoming(item = self::User::{new, delete}) { deny(crate::a); allow(crate::b); }",
        )
        .unwrap_or_else(|e| panic!("{e:?}"));
        let policy = &sections[0].policy;
        let written = ["self::User::new", "self::User::delete"].map(|path| Target {
            path: path.to_owned(),
            mode: Match::Subtree,
        });
        assert_eq!(policy.ranges.len(), 1);
        assert_eq!(policy.ranges[0].targets, written);
        assert_eq!(policy.ranges[0].location.column, 36);
        for rule in &policy.rules {
            assert_eq!(rule.directions.len(), 1);
            assert_eq!(rule.directions[0].side, Side::Incoming);
            assert_eq!(rule.directions[0].scope, Scope::Item(written.to_vec()));
        }
        // A raw identifier is the name without `r#`, in a range as in any target.
        let Declaration(sections) =
            parse("incoming(item = crate::r#type::r#match) { deny(crate::r#fn::{r#mod, plain}); }")
                .unwrap();
        let policy = &sections[0].policy;
        assert_eq!(policy.ranges[0].targets[0].path, "crate::type::match");
        let paths: Vec<_> = (policy.rules[0].targets.iter())
            .map(|t| t.path.as_str())
            .collect();
        assert_eq!(paths, ["crate::fn::mod", "crate::fn::plain"]);
        // allow_only in a range denies local modules by default, like incoming.
        let Declaration(sections) =
            parse("incoming(item = self::A) { allow_only(crate::f); }").unwrap();
        assert_eq!(sections[0].policy.rules[0].domains, [Domain::Local]);

        const ALONE: &str = "item = ... stands alone in incoming(...): it cannot be combined \
                             with an item kind, a usage, deep or another item";
        for (declaration, message, column) in [
            (
                "incoming(item = ::std::fs) {}",
                "item names definitions inside the declaring module, not an external path",
                36,
            ),
            (
                "incoming(item = self::{a, b}::c) {}",
                "a group ends its path; nothing can follow it",
                48,
            ),
            ("incoming(item = self::A, fn) {}", ALONE, 45),
            ("incoming(item = self::A, implement) {}", ALONE, 45),
            ("incoming(fn, item = self::A) {}", ALONE, 33),
            ("incoming(item = self::A, item = self::B) {}", ALONE, 45),
            ("incoming(item = self::A, self::B) {}", ALONE, 45),
            (
                "outgoing(item = self::A) {}",
                "item = ... requires incoming; an outgoing rule names the definition in its \
                 targets",
                29,
            ),
            (
                "incoming(item) {}",
                "expected trait, inherent, fn, struct, enum, union, type, const, static, macro, \
                 implement, construct or deep",
                29,
            ),
            (
                "incoming(item = ) {}",
                "unexpected end of input, expected crate::, self::, super:: or ::",
                36,
            ),
            (
                "incoming(item = User::new) {}",
                "expected crate::, self::, super:: or ::",
                36,
            ),
            (
                "incoming(item = direct(::std)) {}",
                "direct(...) requires a local path; the modules of an external crate are not read",
                36,
            ),
            (
                "incoming(item = self::A) { deny(direct(crate::a)); }",
                "direct(...) requires outgoing; an incoming target is the using module, not a \
                 definition",
                52,
            ),
            (
                "incoming(item = self::A) { deny_transitive(crate::a); }",
                "deny_transitive requires outgoing",
                47,
            ),
            (
                "incoming(item = self::A) { default(external, deny); }",
                "default(external, ...) requires outgoing; incoming rules match local modules only",
                55,
            ),
        ] {
            let (location, text) = parse(declaration).err().unwrap();
            assert_eq!(text, message, "{declaration}");
            assert_eq!(location.column, column, "{declaration}");
        }
    }

    #[test]
    fn parse_deep() {
        let Declaration(sections) = parse(
            "incoming(deep) { allow_only(crate::a, reason = \"x\"); allow(crate::b); \
             expect(crate::c); deny(crate::d); forbid(crate::e); } \
             incoming(deep) { default(deny); } incoming(deep) { default(local, allow); } \
             incoming(deep) {}",
        )
        .unwrap();
        let rules = &sections[0].policy.rules;
        assert_eq!(rules.len(), 7);
        for rule in rules {
            assert_eq!(rule.directions, [Direction::DEEP]);
        }
        // Local modules only, like every incoming.
        for rule in [&rules[0], &rules[5], &rules[6]] {
            assert_eq!(rule.domains, [Domain::Local]);
        }
        // Beside kinds and usages, the same rule in each scope.
        let Declaration(sections) =
            parse("incoming(deep, construct, fn) { deny(crate::a); }").unwrap();
        let spelled: Vec<_> = (sections[0].policy.rules[0].directions.iter())
            .map(Direction::keyword)
            .collect();
        assert_eq!(
            spelled,
            ["incoming(deep)", "incoming(construct)", "incoming(fn)"]
        );
        const OUTGOING: &str = "deep requires incoming; a reference is deep with respect to \
                                the module that declares incoming(deep)";
        for (declaration, message, column) in [
            ("outgoing(deep) {}", OUTGOING, 29),
            ("outgoing(fn, deep) {}", OUTGOING, 33),
            ("outgoing(deep) { deny(crate::a); }", OUTGOING, 29),
            ("incoming(deep, deep) {}", "duplicate incoming deep", 35),
            ("incoming(deep = self::a) {}", "expected `,`", 34),
            (
                "incoming(deep, item = self::A) {}",
                "item = ... stands alone in incoming(...): it cannot be combined with an item \
                 kind, a usage, deep or another item",
                35,
            ),
            (
                "incoming(deep) { deny_transitive(crate::a); }",
                "deny_transitive requires outgoing",
                37,
            ),
            (
                "incoming(deep) { default(external, deny); }",
                "default(external, ...) requires outgoing; incoming rules match local modules only",
                45,
            ),
            (
                "incoming(deep) { deny(direct(crate::a)); }",
                "direct(...) requires outgoing; an incoming target is the using module, not a \
                 definition",
                42,
            ),
        ] {
            let (location, text) = parse(declaration).err().unwrap();
            assert_eq!(text, message, "{declaration}");
            assert_eq!(location.column, column, "{declaration}");
        }
    }

    #[test]
    fn reject_invalid_kinds() {
        for declaration in [
            "incoming() {}",
            "incoming(foo) {}",
            "incoming(trait,trait) {}",
            "incoming(fn) { deny_transitive(crate::foo); }",
            "outgoing() {}",
            "outgoing(foo) {}",
            "outgoing(fn, fn) {}",
            "outgoing(fn) { deny_transitive(crate::a); }",
            "outgoing(fn) { default(external, deny); }",
            "outgoing(fn) { default(external, allow); }",
        ] {
            assert!(parse(declaration).is_err(), "{declaration}");
        }
    }

    #[test]
    fn accept_outgoing_kinds_with_every_direct_operation() {
        use crate::model::{Action, Direction, Domain, Kind, Operation, Side};
        assert!(parse("outgoing(fn) {}").is_ok());
        let declaration = parse(
            "outgoing(inherent, fn) {
                allow(crate::a); allow_only(crate::b); deny(direct(crate::c));
                forbid(crate::d); default(deny); default(local, allow);
            }",
        )
        .unwrap();
        let rules = &declaration.0[0].policy.rules;
        assert_eq!(
            rules.iter().map(|r| r.operation).collect::<Vec<_>>(),
            [
                Operation::Allow,
                Operation::AllowOnly,
                Operation::Deny,
                Operation::Forbid,
                Operation::Default(Action::Deny),
                Operation::Default(Action::Allow),
            ]
        );
        for rule in rules {
            assert_eq!(
                rule.directions,
                [Kind::Inherent, Kind::Function].map(|k| Direction::kind(Side::Outgoing, k))
            );
        }
        // No external domain: default(deny) and allow_only cover local paths only, and
        // an allow_only of external paths alone sets no default.
        assert_eq!(rules[1].domains, [Domain::Local]);
        assert_eq!(rules[4].domains, [Domain::Local]);
        let declaration = parse("outgoing(fn) { allow_only(); allow_only(::std); }").unwrap();
        let rules = &declaration.0[0].policy.rules;
        assert_eq!(rules[0].domains, [Domain::Local]);
        assert_eq!(rules[1].domains, []);
    }

    #[test]
    fn expect_goes_wherever_allow_goes_and_needs_a_target() {
        use crate::model::Operation;
        for header in [
            "outgoing",
            "incoming",
            "outgoing(struct, fn)",
            "incoming(trait)",
            "outgoing(construct)",
            "incoming(implement)",
            "incoming(item = self::A)",
        ] {
            let body = format!(
                "{header} {{ expect(crate::a); expect(crate::{{b, c}}, exact(crate::d), \
                 reason = \"until the migration\"); }}"
            );
            let Declaration(sections) = parse(&body).unwrap_or_else(|e| panic!("{header}: {e:?}"));
            let rules = &sections[0].policy.rules;
            assert_eq!(rules.len(), 2, "{header}");
            for rule in rules {
                assert_eq!(rule.operation, Operation::Expect, "{header}");
                // An expect sets no default.
                assert_eq!(rule.domains, [], "{header}");
            }
            assert_eq!(rules[0].reason, None);
            assert_eq!(rules[1].targets.len(), 3);
            assert_eq!(rules[1].reason.as_deref(), Some("until the migration"));
        }
        assert!(parse("outgoing { expect(direct(crate::a), ::serde); }").is_ok());
        // Located at the closing parenthesis, like forbid().
        for (body, column) in [
            ("outgoing { expect(); }", 38),
            ("incoming(fn) { expect(); }", 42),
            ("incoming(item = self::A) { expect(); }", 54),
        ] {
            let (location, message) = parse(body).err().expect(body);
            assert_eq!(
                message, "unexpected end of input, expect requires at least one path",
                "{body}"
            );
            assert_eq!((location.line, location.column), (3, column), "{body}");
        }
        let (_, message) = parse("incoming { expect(direct(crate::a)); }")
            .err()
            .unwrap();
        assert!(
            message.starts_with("direct(...) requires outgoing"),
            "{message}"
        );
    }

    #[test]
    fn accept_usages_beside_kinds() {
        use crate::model::{Action, Direction, Domain, Kind, Operation, Side, Usage};
        let declaration = parse(
            "incoming(trait, implement) { allow_only(crate::a); }
             outgoing(construct, implement) {
                allow(crate::a); deny(direct(crate::c)); forbid(crate::d);
                default(deny); allow_only(); allow_only(::std);
             }",
        )
        .unwrap();
        let rules = &declaration.0[0].policy.rules;
        assert_eq!(
            rules[0].directions,
            [
                Direction::kind(Side::Incoming, Kind::Trait),
                Direction::usage(Side::Incoming, Usage::Implement)
            ]
        );
        for rule in &rules[1..] {
            assert_eq!(
                rule.directions,
                [Usage::Construct, Usage::Implement].map(|u| Direction::usage(Side::Outgoing, u))
            );
        }
        // Like a kind, a usage has no external domain.
        assert_eq!(rules[4].operation, Operation::Default(Action::Deny));
        assert_eq!(rules[4].domains, [Domain::Local]);
        assert_eq!(rules[5].domains, [Domain::Local]);
        assert_eq!(rules[6].domains, []);
        for (declaration, message, column) in [
            (
                "outgoing(construct) { default(external, deny); }",
                "default(external, ...) requires outgoing without usages; outgoing(usage) \
                 rules match only definitions of this crate",
                50,
            ),
            (
                "outgoing(implement) { deny_transitive(crate::a); }",
                "deny_transitive requires outgoing without usages; a path through modules \
                 has no usage",
                42,
            ),
            (
                "incoming(implement) { default(external, deny); }",
                "default(external, ...) requires outgoing; incoming rules match local modules only",
                50,
            ),
            (
                "incoming(construct) { deny(direct(crate::a)); }",
                "direct(...) requires outgoing; an incoming target is the using module, not a \
                 definition",
                47,
            ),
            (
                "incoming(implement, implement) {}",
                "duplicate incoming usage",
                40,
            ),
            (
                "incoming(trait, construct, trait) {}",
                "duplicate incoming item kind",
                47,
            ),
            (
                "incoming(call) {}",
                "expected trait, inherent, fn, struct, enum, union, type, const, static, macro, \
                 implement, construct or deep",
                29,
            ),
        ] {
            let (location, text) = parse(declaration).err().unwrap();
            assert_eq!(text, message, "{declaration}");
            assert_eq!(
                (location.line, location.column),
                (3, column),
                "{declaration}"
            );
        }
    }

    #[test]
    fn outgoing_kind_errors_say_what_is_wrong_where() {
        for (declaration, message, column) in [
            (
                "outgoing(fn) { default(external, deny); }",
                "default(external, ...) requires outgoing without kinds; outgoing(kind) rules \
                 match only definitions of this crate",
                43,
            ),
            (
                "outgoing(fn) { deny_transitive(crate::a); }",
                "deny_transitive requires outgoing without kinds; a path through modules has \
                 no kind",
                35,
            ),
            (
                "outgoing() {}",
                "unexpected end of input, expected at least one outgoing item kind or usage",
                29,
            ),
            ("outgoing(fn, fn) {}", "duplicate outgoing item kind", 33),
            (
                "incoming { deny(direct(crate::a)); }",
                "direct(...) requires outgoing; an incoming target is the using module, not a \
                 definition",
                36,
            ),
        ] {
            let (location, text) = parse(declaration).err().unwrap();
            assert_eq!(text, message, "{declaration}");
            assert_eq!(
                (location.line, location.column),
                (3, column),
                "{declaration}"
            );
        }
    }

    #[test]
    fn accept_every_kind_and_reject_impl() {
        use crate::model::{Direction, Kind};
        let all = Kind::ALL.map(Kind::keyword).join(", ");
        assert_eq!(
            all,
            "trait, inherent, fn, struct, enum, union, type, const, static, macro"
        );
        let declaration = parse(&format!("incoming({all}) {{ deny(crate::ui); }}")).unwrap();
        assert_eq!(
            declaration.0[0].policy.rules[0].directions,
            Kind::ALL.map(|k| Direction::kind(crate::model::Side::Incoming, k))
        );
        // `impl` is a keyword, not a kind; the error points at it.
        let (location, message) = parse("incoming(impl) {}").err().unwrap();
        assert_eq!(
            message,
            "expected trait, inherent, fn, struct, enum, union, type, const, static, macro, \
             implement, construct or deep"
        );
        assert_eq!((location.line, location.column), (3, 29));
    }

    #[test]
    fn parse_defaults_strictly() {
        for declaration in [
            "outgoing { default(local, deny); default(external, allow); }",
            "outgoing { default(deny); } incoming { default(allow); }",
            "incoming(struct, enum) { default(local, deny); allow(crate::a); }",
        ] {
            assert!(parse(declaration).is_ok(), "{declaration}");
        }
        for declaration in [
            "outgoing { default(); }",
            "outgoing { default(local); }",
            "outgoing { default(deny,); }",
            "outgoing { default(local, deny,); }",
            "outgoing { default(deny, local); }",
            "outgoing { default(local, deny, allow); }",
            "outgoing { default(any, deny); }",
            "outgoing { default(crate::a); }",
            "outgoing { default(local, deny) }",
            "incoming { default(external, deny); }",
            "incoming(fn) { default(external, allow); }",
        ] {
            assert!(parse(declaration).is_err(), "{declaration}");
        }
    }

    #[test]
    fn forbid_takes_paths_in_every_direction() {
        for declaration in [
            "outgoing { forbid(crate::a, ::std::fs, exact(crate::b)); }",
            "incoming { forbid(crate::**::c); }",
            "incoming(trait, fn) { forbid(super::d); }",
        ] {
            assert!(parse(declaration).is_ok(), "{declaration}");
        }
        for declaration in [
            "outgoing { forbid(); }",
            "outgoing { default(forbid); }",
            "outgoing { default(local, forbid); }",
            "outgoing { forbid_transitive(crate::a); }",
            "outgoing { forbid(a); }",
        ] {
            assert!(parse(declaration).is_err(), "{declaration}");
        }
    }

    // The reason of each rule and of acyclic(), in declaration order.
    fn reasons(body: &str) -> Vec<Option<String>> {
        let declaration = parse(body).unwrap_or_else(|e| panic!("{body}: {e:?}"));
        declaration
            .0
            .iter()
            .flat_map(|section| {
                let policy = &section.policy;
                policy
                    .rules
                    .iter()
                    .chain(&policy.transitive)
                    .map(|rule| rule.reason.clone())
                    .chain(policy.acyclic.iter().map(|a| a.reason.clone()))
            })
            .collect()
    }

    #[test]
    fn every_operation_takes_a_reason_as_its_last_argument() {
        for (declaration, expected) in [
            ("outgoing { deny(crate::a, reason = \"why\"); }", "why"),
            ("outgoing { deny(crate::a, reason = \"why\",); }", "why"),
            (
                "outgoing { allow(crate::a, ::b, reason = \"why\"); }",
                "why",
            ),
            (
                "outgoing { allow_only(exact(crate::a), reason = \"why\"); }",
                "why",
            ),
            ("outgoing { allow_only(reason = \"why\"); }", "why"),
            ("incoming { allow_only(reason = \"why\",); }", "why"),
            (
                "outgoing { forbid(::reqwest, ::hyper, reason = \"why\"); }",
                "why",
            ),
            (
                "outgoing { deny_transitive(crate::a, reason = \"why\"); }",
                "why",
            ),
            ("outgoing { default(deny, reason = \"why\"); }", "why"),
            (
                "outgoing { default(local, deny, reason = \"why\",); }",
                "why",
            ),
            (
                "incoming(struct) { default(allow, reason = \"why\"); }",
                "why",
            ),
            ("acyclic(reason = \"why\");", "why"),
            ("for(*) { acyclic(reason = \"why\",); }", "why"),
            // Raw strings keep quotes and backslashes; escapes are read as Rust does.
            (
                "outgoing { deny(crate::a, reason = r\"a \\ b\"); }",
                "a \\ b",
            ),
            (
                "outgoing { deny(crate::a, reason = r#\"say \"x\"\"#); }",
                "say \"x\"",
            ),
            (
                "outgoing { deny(crate::a, reason = \"tab\\there\"); }",
                "tab\there",
            ),
            (
                "outgoing { deny(crate::a, reason = \"理由を書く\"); }",
                "理由を書く",
            ),
        ] {
            assert_eq!(
                reasons(declaration),
                [Some(expected.to_owned())],
                "{declaration}"
            );
        }
        // A line break of the source is a line feed, in a raw string as in a plain one.
        for declaration in [
            "outgoing { deny(crate::a, reason = r\"via\r\nRequest\"); }",
            "outgoing { deny(crate::a, reason = \"via\r\nRequest\"); }",
            "outgoing { deny(crate::a, reason = r\"via\nRequest\"); }",
        ] {
            assert_eq!(
                reasons(declaration),
                [Some("via\nRequest".to_owned())],
                "{declaration:?}"
            );
        }
        // Each acyclic(...) of a section is a rule of its own, with its own reason.
        assert_eq!(
            reasons("acyclic(reason = \"first\"); acyclic(); acyclic(reason = \"third\");"),
            [Some("first".to_owned()), None, Some("third".to_owned())]
        );
        // One reason for one rule; a rule without one has none.
        assert_eq!(
            reasons(
                "outgoing { deny(crate::a, reason = \"x\"); deny(crate::b); default(deny); } \
                 acyclic();"
            ),
            [Some("x".to_owned()), None, None, None]
        );
    }

    #[test]
    fn reject_a_reason_that_is_misplaced_repeated_empty_or_no_string() {
        let column = |body: &str, at: &str| 19 + body.find(at).unwrap() + 1;
        for (declaration, at, message) in [
            (
                "outgoing { deny(reason = \"x\", crate::a); }",
                "reason",
                "reason must be the last argument",
            ),
            (
                "outgoing { deny(crate::a, reason = \"x\", crate::b); }",
                "reason",
                "reason must be the last argument",
            ),
            (
                "outgoing { default(reason = \"x\", deny); }",
                "reason",
                "expected default(allow|deny) or default(local|external, allow|deny), each \
                 with an optional reason = \"...\" at the end",
            ),
            (
                "outgoing { default(local, reason = \"x\", deny); }",
                "reason",
                "reason must be the last argument",
            ),
            (
                "outgoing { deny(crate::a, reason = \"x\", reason = \"y\"); }",
                "reason = \"y\"",
                "duplicate reason",
            ),
            (
                "outgoing { default(deny, reason = \"x\", reason = \"y\"); }",
                "reason = \"y\"",
                "duplicate reason",
            ),
            (
                "acyclic(reason = \"x\", reason = \"y\");",
                "reason = \"y\"",
                "duplicate reason",
            ),
            (
                "outgoing { deny(crate::a, reason = \"\"); }",
                "\"\"",
                "reason must not be empty",
            ),
            (
                "outgoing { allow_only(reason = r#\"\"#); }",
                "r#",
                "reason must not be empty",
            ),
            (
                "acyclic(reason = \"\");",
                "\"\"",
                "reason must not be empty",
            ),
            (
                "outgoing { deny(crate::a, reason = 1); }",
                "1",
                "expected string literal",
            ),
            (
                "outgoing { deny(crate::a, reason = why); }",
                "why",
                "expected string literal",
            ),
            (
                "outgoing { deny(crate::a, reason = b\"x\"); }",
                "b\"x\"",
                "expected string literal",
            ),
            (
                "outgoing { deny(crate::a, reason = \"x\"suffix); }",
                "\"x\"suffix",
                "expected string literal",
            ),
            (
                "outgoing { default(deny, reason = true); }",
                "true",
                "expected string literal",
            ),
            ("acyclic(reason = ::a);", "::a", "expected string literal"),
            ("outgoing { deny(crate::a, reason); }", ");", "expected `=`"),
            (
                "outgoing { deny(crate::a, reason \"x\"); }",
                "\"x\"",
                "expected `=`",
            ),
            (
                "outgoing { deny(crate::a reason = \"x\"); }",
                "reason",
                "expected `,`",
            ),
            (
                "outgoing { forbid(reason = \"x\"); }",
                ");",
                "forbid requires at least one path",
            ),
            (
                "outgoing { deny_transitive(reason = \"x\"); }",
                ");",
                "deny_transitive requires local crate paths",
            ),
            (
                "outgoing { expect(reason = \"x\"); }",
                ");",
                "expect requires at least one path",
            ),
            (
                "acyclic(crate::a, reason = \"x\");",
                "crate",
                "acyclic takes only depth = N and reason = \"...\"",
            ),
        ] {
            let Err((location, text)) = parse(declaration) else {
                panic!("{declaration} parsed");
            };
            assert!(text.ends_with(message), "{declaration}: {text}");
            assert_eq!(
                (location.line, location.column),
                (3, column(declaration, at)),
                "{declaration}: {text}"
            );
        }
    }

    // The targets of the first rule, as they are displayed.
    fn targets(body: &str) -> Vec<String> {
        let declaration = parse(body).unwrap_or_else(|e| panic!("{body}: {e:?}"));
        let policy = &declaration.0[0].policy;
        let rule = policy.rules.iter().chain(&policy.transitive).next();
        rule.unwrap()
            .targets
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn groups_expand_to_targets_left_to_right_and_depth_first() {
        for (list, expected) in [
            ("crate::a::{self, b::*}", vec!["crate::a", "crate::a::b::*"]),
            ("::{std::fs, tokio}", vec!["::std::fs", "::tokio"]),
            (
                "exact(crate::a::{b, c})",
                vec!["exact(crate::a::b)", "exact(crate::a::c)"],
            ),
            ("super::{x, y}", vec!["super::x", "super::y"]),
            ("self::{self, x}", vec!["self", "self::x"]),
            ("super::super::{x}", vec!["super::super::x"]),
            (
                "crate::infra::{db, http, filesystem}, ::std::{fs, net, process}, ::tokio::{fs, net}",
                vec![
                    "crate::infra::db",
                    "crate::infra::http",
                    "crate::infra::filesystem",
                    "::std::fs",
                    "::std::net",
                    "::std::process",
                    "::tokio::fs",
                    "::tokio::net",
                ],
            ),
            (
                "crate::{ domain::{entities, value_objects}, application::ports, shared, }",
                vec![
                    "crate::domain::entities",
                    "crate::domain::value_objects",
                    "crate::application::ports",
                    "crate::shared",
                ],
            ),
            // Groups nest to any depth, and `self` names the path before its own group.
            (
                "crate::{a::{b::{self, c}, d}, e}",
                vec!["crate::a::b", "crate::a::b::c", "crate::a::d", "crate::e"],
            ),
            (
                "crate::**::{self, *::{x, **}}",
                vec!["crate::**", "crate::**::*::x", "crate::**::*::**"],
            ),
            ("crate::{self}", vec!["crate"]),
            ("::{a::{self}}", vec!["::a"]),
            // A target the rule already has is dropped, an exact one apart from a plain.
            (
                "crate::a, crate::{a, b, a}, exact(crate::{a, a}), crate::b",
                vec!["crate::a", "crate::b", "exact(crate::a)"],
            ),
            (
                "crate::{a, b}, reason = \"why\"",
                vec!["crate::a", "crate::b"],
            ),
        ] {
            for operation in ["deny", "allow", "allow_only", "forbid"] {
                let body = format!("outgoing {{ {operation}({list}); }}");
                assert_eq!(targets(&body), expected, "{body}");
            }
        }
        assert_eq!(
            targets("outgoing { deny_transitive(crate::{a, b::{c, d}}); }"),
            ["crate::a", "crate::b::c", "crate::b::d"]
        );
        assert_eq!(
            targets("incoming(fn) { deny(crate::{a, b}); }"),
            ["crate::a", "crate::b"]
        );
    }

    #[test]
    fn direct_wraps_a_local_path_of_an_outgoing_rule() {
        for (list, expected) in [
            ("direct(crate::domain)", vec!["direct(crate::domain)"]),
            ("direct(crate::*)", vec!["direct(crate::*)"]),
            ("direct(crate::**::model)", vec!["direct(crate::**::model)"]),
            (
                "direct(crate::{a, b::{self, c}})",
                vec![
                    "direct(crate::a)",
                    "direct(crate::b)",
                    "direct(crate::b::c)",
                ],
            ),
            ("direct(self)", vec!["direct(self)"]),
            ("direct(super::a)", vec!["direct(super::a)"]),
            // The three forms of one path are three targets.
            (
                "crate::a, exact(crate::a), direct(crate::a), direct(crate::{a})",
                vec!["crate::a", "exact(crate::a)", "direct(crate::a)"],
            ),
            (
                "direct(crate::a), reason = \"why\"",
                vec!["direct(crate::a)"],
            ),
        ] {
            for operation in ["deny", "allow", "allow_only", "forbid", "deny_transitive"] {
                let body = format!("outgoing {{ {operation}({list}); }}");
                assert_eq!(targets(&body), expected, "{body}");
            }
        }
        const OUTGOING: &str = "direct(...) requires outgoing; an incoming target is the using \
                                module, not a definition";
        const LOCAL: &str =
            "direct(...) requires a local path; the modules of an external crate are not read";
        let column = |body: &str, at: &str| 19 + body.find(at).unwrap() + 1;
        for (declaration, at, message) in [
            ("incoming { deny(direct(crate::ui)); }", "direct", OUTGOING),
            (
                "incoming { allow_only(crate::a, direct(crate::ui)); }",
                "direct",
                OUTGOING,
            ),
            ("incoming { forbid(direct(self)); }", "direct", OUTGOING),
            (
                "incoming(struct) { allow(direct(crate::{a, b})); }",
                "direct",
                OUTGOING,
            ),
            ("outgoing { deny(direct(::std::fs)); }", "direct", LOCAL),
            (
                "outgoing { allow(crate::a, direct(::{std::fs, tokio})); }",
                "direct",
                LOCAL,
            ),
            ("outgoing { deny(direct(::vec)); }", "direct", LOCAL),
            // The external path is the error, whatever the direction.
            ("incoming { deny(direct(::std::fs)); }", "direct", LOCAL),
            (
                "outgoing { deny(direct(crate::a, crate::b)); }",
                ", crate::b",
                "expected one path",
            ),
            (
                "outgoing { deny(direct(exact(crate::a))); }",
                "exact",
                "expected crate::, self::, super:: or ::",
            ),
            (
                "outgoing { deny(direct()); }",
                "));",
                "expected crate::, self::, super:: or ::",
            ),
            ("outgoing { deny(direct); }", ");", "expected parentheses"),
        ] {
            let Err((location, text)) = parse(declaration) else {
                panic!("{declaration} parsed");
            };
            assert!(text.ends_with(message), "{declaration}: {text}");
            assert_eq!(
                (location.line, location.column),
                (3, column(declaration, at)),
                "{declaration}: {text}"
            );
        }
    }

    #[test]
    fn each_form_matches_its_part_of_a_module() {
        use super::{Match, Target, hits};
        let target = |path: &str, mode| Target {
            path: path.to_owned(),
            mode,
        };
        // (target, defining module, item) with whether the target matches.
        const DOMAIN: &str = "crate::domain";
        const SUB: &str = "crate::domain::sub";
        let items = [
            (DOMAIN, "crate::domain"),
            (DOMAIN, "crate::domain::User"),
            (DOMAIN, "crate::domain::User::new"),
            (DOMAIN, "crate::domain::load"),
            (SUB, "crate::domain::sub"),
            (SUB, "crate::domain::sub::f"),
        ];
        for (path, mode, expected) in [
            (DOMAIN, Match::Subtree, [true; 6]),
            (
                DOMAIN,
                Match::Exact,
                [true, false, false, false, false, false],
            ),
            (
                DOMAIN,
                Match::Direct,
                [false, true, true, true, false, false],
            ),
            (
                "crate::*",
                Match::Direct,
                [false, true, true, true, false, false],
            ),
            (
                "crate::**",
                Match::Direct,
                [false, true, true, true, false, true],
            ),
            (
                "crate::domain::User",
                Match::Exact,
                [false, true, false, false, false, false],
            ),
            (
                "crate::domain::User::*",
                Match::Subtree,
                [false, false, true, false, false, false],
            ),
            // A type is no module, so it defines nothing directly.
            ("crate::domain::User", Match::Direct, [false; 6]),
        ] {
            let target = target(path, mode);
            let found = items.map(|(module, item)| hits(&target, Some(module), item));
            assert_eq!(found, expected, "{target}");
        }
        // What `crate::domain` matches is, without overlap, the module itself, its
        // direct definitions and the subtrees of its child modules.
        let parts = [
            target(DOMAIN, Match::Exact),
            target(DOMAIN, Match::Direct),
            target(SUB, Match::Subtree),
        ];
        for (module, item) in items {
            let matching = parts.iter().filter(|t| hits(t, Some(module), item));
            assert_eq!(matching.count(), 1, "{item}");
        }
        // An incoming check passes the using module as both: direct never matches it.
        assert!(!hits(&target(DOMAIN, Match::Direct), Some(DOMAIN), DOMAIN));
        // An external path has no defining module.
        assert!(!hits(&target("::std", Match::Direct), None, "::std::fs"));
        assert!(!hits(&target(DOMAIN, Match::Direct), None, "::domain::x"));
    }

    #[test]
    fn reject_malformed_groups_at_the_offending_token() {
        let column = |body: &str, at: &str| 19 + body.find(at).unwrap() + 1;
        const PREFIX: &str = "expected crate::, self::, super:: or ::";
        for (declaration, at, message) in [
            (
                "outgoing { deny(crate::{a, b}::c); }",
                "::c",
                "a group ends its path; nothing can follow it",
            ),
            (
                "outgoing { deny(crate::{a::{b}::c}); }",
                "::c",
                "a group ends its path; nothing can follow it",
            ),
            (
                "outgoing { deny(crate::a::{}); }",
                "});",
                "expected at least one path in the group",
            ),
            (
                "outgoing { deny(crate::a::{b, c::{}}); }",
                "}});",
                "expected at least one path in the group",
            ),
            ("outgoing { deny({crate::a}); }", "{crate", PREFIX),
            ("outgoing { deny({crate::a, ::std}); }", "{crate", PREFIX),
            ("outgoing { deny(exact({crate::a})); }", "{crate", PREFIX),
            ("outgoing { deny(a::{b, c}); }", "a::", PREFIX),
            (
                "outgoing { deny(crate::{crate::a}); }",
                "crate::a}",
                "crate, super and :: go before the group, not inside it",
            ),
            (
                "outgoing { deny(crate::{a, super::b}); }",
                "super",
                "crate, super and :: go before the group, not inside it",
            ),
            (
                "outgoing { deny(crate::{::std}); }",
                "::std",
                "crate, super and :: go before the group, not inside it",
            ),
            ("outgoing { deny(crate::{{a}}); }", "{a}", "expected ident"),
            (
                "outgoing { deny(crate::a::{self::b}); }",
                "self",
                "self in a group stands alone; write the segments without self::",
            ),
            (
                "outgoing { deny(::{self, std}); }",
                "self",
                "self in a group stands for the path before the group, and there is none",
            ),
            ("outgoing { deny(crate::{a b}); }", "b}", "expected `,`"),
            ("outgoing { deny(crate::{,}); }", ",}", "expected ident"),
            (
                "outgoing { deny(exact(crate::{a}, crate::b)); }",
                ", crate::b",
                "expected one path",
            ),
            (
                "outgoing { deny_transitive(crate::a, ::{b, c}); }",
                "::{b",
                "deny_transitive requires local crate paths",
            ),
            (
                "for({self, a}) { acyclic(); }",
                "self",
                "self in a group stands for the path before the group, and there is none",
            ),
            (
                "for({crate::a, super::b, a}) { acyclic(); }",
                "crate::a",
                "write it without crate, self, super or ::",
            ),
            (
                "for({a, super::b}) { acyclic(); }",
                "super",
                "write it without crate, self, super or ::",
            ),
            (
                "for(a::{b, ::c}) { acyclic(); }",
                "::c",
                "write it without crate, self, super or ::",
            ),
            (
                "for(crate::a) { acyclic(); }",
                "crate",
                "write it without crate, self, super or ::",
            ),
            (
                "for(self::a) { acyclic(); }",
                "self",
                "write it without crate, self, super or ::",
            ),
            (
                "for(self) { acyclic(); }",
                "self",
                "write it without crate, self, super or ::",
            ),
            (
                "for(::a) { acyclic(); }",
                "::a",
                "write it without crate, self, super or ::",
            ),
            (
                "for({}) { acyclic(); }",
                "}) {",
                "expected at least one path in the group",
            ),
            ("for(a::{b, c::}) { acyclic(); }", "}) {", "expected ident"),
        ] {
            let Err((location, text)) = parse(declaration) else {
                panic!("{declaration} parsed");
            };
            assert!(text.ends_with(message), "{declaration}: {text}");
            assert_eq!(
                (location.line, location.column),
                (3, column(declaration, at)),
                "{declaration}: {text}"
            );
        }
    }

    #[test]
    fn selectors_expand_groups_anywhere_in_the_glob() {
        for (written, shown, expected) in [
            ("a", "a", vec!["a"]),
            ("{a, b,}", "{a,b}", vec!["a", "b"]),
            (
                "{a, b}::**::{c, d}",
                "{a,b}::**::{c,d}",
                vec!["a::**::c", "a::**::d", "b::**::c", "b::**::d"],
            ),
            (
                "a::{self, b::{c, d}, *}",
                "a::{self,b::{c,d},*}",
                vec!["a", "a::b::c", "a::b::d", "a::*"],
            ),
            (
                "{a::b, c}::{self, d}::e",
                "{a::b,c}::{self,d}::e",
                vec!["a::b::e", "a::b::d::e", "c::e", "c::d::e"],
            ),
            ("{{a, b}::x, c}", "{{a,b}::x,c}", vec!["a::x", "b::x", "c"]),
            // Each distinct glob once.
            ("{a, b, a}::{c, c}", "{a,b,a}::{c,c}", vec!["a::c", "b::c"]),
        ] {
            let body = format!("for({written}) {{ acyclic(); }}");
            let declaration = parse(&body).unwrap_or_else(|e| panic!("{body}: {e:?}"));
            let section = &declaration.0[0];
            assert_eq!(section.selector.as_deref(), Some(shown), "{body}");
            assert_eq!(section.selectors, expected, "{body}");
        }
        // Repeated choices do not multiply: 40 groups of two give 41 globs, not 2^40.
        let body = format!("for(a{}) {{ acyclic(); }}", "::{self, b}".repeat(40));
        assert_eq!(parse(&body).unwrap().0[0].selectors.len(), 41);
        let plain = parse("acyclic();").unwrap();
        assert_eq!(plain.0[0].selector, None);
        assert!(plain.0[0].selectors.is_empty());
    }

    #[test]
    fn a_selector_selects_what_any_of_its_globs_matches() {
        let globs = ["a::**::c".to_owned(), "b".to_owned()];
        for (candidate, expected) in [
            ("crate::m::a::c", true),
            ("crate::m::a::x::y::c", true),
            ("crate::m::b", true),
            ("crate::m::b::c", false),
            ("crate::m::a", false),
            ("crate::m", false),
            ("crate::a::c", false),
        ] {
            assert_eq!(
                super::selects("crate::m", candidate, &globs),
                expected,
                "{candidate}"
            );
        }
        assert!(!super::selects("crate::m", "crate::m::b", &[]));
    }

    // The depth and reason of each acyclic(...), in declaration order.
    fn acyclic(body: &str) -> Vec<(Option<usize>, Option<String>)> {
        let declaration = parse(body).unwrap_or_else(|e| panic!("{body}: {e:?}"));
        (declaration.0.iter())
            .flat_map(|section| &section.policy.acyclic)
            .map(|a| (a.depth, a.reason.clone()))
            .collect()
    }

    #[test]
    fn acyclic_takes_a_depth_and_a_reason_in_either_order() {
        let why = || Some("why".to_owned());
        for (declaration, expected) in [
            ("acyclic();", (None, None)),
            ("acyclic(depth = 1);", (Some(1), None)),
            ("acyclic(depth = 12,);", (Some(12), None)),
            ("acyclic(reason = \"why\");", (None, why())),
            ("acyclic(depth = 1, reason = \"why\");", (Some(1), why())),
            ("acyclic(reason = \"why\", depth = 1);", (Some(1), why())),
            ("acyclic(reason = \"why\", depth = 2,);", (Some(2), why())),
            ("for(*) { acyclic(depth = 3); }", (Some(3), None)),
        ] {
            assert_eq!(acyclic(declaration), [expected], "{declaration}");
        }
        // Several in one section are rules of their own, in the order written.
        let section = "acyclic(); acyclic(depth = 1); outgoing { deny(crate::a); } acyclic();";
        assert_eq!(
            acyclic(section),
            [(None, None), (Some(1), None), (None, None)]
        );
        let Declaration(sections) = parse(section).unwrap();
        let columns: Vec<_> = (sections[0].policy.acyclic.iter())
            .map(|a| (a.location.column, a.location.end_column))
            .collect();
        assert_eq!(columns, [(20, 27), (31, 38), (80, 87)]);
    }

    #[test]
    fn reject_a_depth_that_is_no_positive_integer_and_repeated_or_unknown_arguments() {
        const DEPTH: &str = "depth takes an integer literal of 1 or more";
        const NAMES: &str = "acyclic takes only depth = N and reason = \"...\"";
        let column = |body: &str, at: &str| 19 + body.find(at).unwrap() + 1;
        for (declaration, at, message) in [
            ("acyclic(depth = 0);", "0", DEPTH),
            ("acyclic(depth = -1);", "-1", DEPTH),
            ("acyclic(depth = 1.5);", "1.5", DEPTH),
            ("acyclic(depth = \"1\");", "\"1\"", DEPTH),
            ("acyclic(depth = one);", "one", DEPTH),
            ("acyclic(depth = 1usize);", "1usize", DEPTH),
            ("acyclic(depth = 99999999999999999999999);", "9999", DEPTH),
            ("acyclic(depth = );", ");", DEPTH),
            ("acyclic(depth);", ");", "expected `=`"),
            (
                "acyclic(depth = 1, depth = 2);",
                "depth = 2",
                "duplicate depth",
            ),
            (
                "acyclic(depth = 1, depth = 1);",
                "depth = 1);",
                "duplicate depth",
            ),
            (
                "acyclic(depth = 1, reason = \"x\", depth = 2);",
                "depth = 2",
                "duplicate depth",
            ),
            (
                "acyclic(reason = \"x\", depth = 1, reason = \"y\");",
                "reason = \"y\"",
                "duplicate reason",
            ),
            (
                "acyclic(depth = 1 reason = \"x\");",
                "reason",
                "expected `,`",
            ),
            ("acyclic(crate::a);", "crate", NAMES),
            ("acyclic(depth = 1, crate::a);", "crate", NAMES),
            ("acyclic(layers = 1);", "layers", NAMES),
            ("acyclic(1);", "1", NAMES),
            ("acyclic(, depth = 1);", ", depth", NAMES),
        ] {
            let Err((location, text)) = parse(declaration) else {
                panic!("{declaration} parsed");
            };
            assert!(text.ends_with(message), "{declaration}: {text}");
            assert_eq!(
                (location.line, location.column),
                (3, column(declaration, at)),
                "{declaration}: {text}"
            );
        }
    }

    #[test]
    fn an_unknown_section_names_the_sections_that_exist() {
        for declaration in ["reexport { deny(crate::foo); }", "sideways {}"] {
            let (location, message) = parse(declaration).err().unwrap();
            assert_eq!(message, "expected acyclic(), outgoing or incoming");
            assert_eq!((location.line, location.column), (3, 20), "{declaration}");
        }
    }

    #[test]
    fn reject_unsupported_graph_rules() {
        for declaration in [
            "acyclic(crate::foo);",
            "incoming { deny_transitive(crate::foo); }",
            "reexport { deny(crate::foo); }",
            "outgoing { deny_transitive(); }",
            "outgoing { deny_transitive(::std); }",
        ] {
            assert!(parse(declaration).is_err(), "{declaration}");
        }
    }
}
