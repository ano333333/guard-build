//! The rule vocabulary shared by the parser, the layers, the lints and the public API:
//! what a rule checks ([`Direction`], [`Kind`], [`Domain`]), what it does ([`Operation`],
//! [`Action`]), what it names ([`Target`]), and how each is spelled in a declaration.

/// Which references a rule checks: those leaving the owner, those entering it, or those
/// entering it through one kind of definition (`incoming(trait)`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Direction {
    Outgoing,
    Incoming,
    Classified(Kind),
}

impl Direction {
    /// Spelling used in declarations, such as `incoming(trait)`.
    pub fn keyword(self) -> String {
        match self {
            Self::Outgoing => "outgoing".into(),
            Self::Incoming => "incoming".into(),
            Self::Classified(kind) => format!("incoming({})", kind.keyword()),
        }
    }

    /// The directions of one rule as declared: `outgoing`, `incoming` or
    /// `incoming(struct, enum)`. Empty for `acyclic()`.
    pub fn spelling(directions: &[Direction]) -> String {
        let kinds: Vec<_> = directions
            .iter()
            .filter_map(|d| match d {
                Direction::Classified(k) => Some(k.keyword()),
                _ => None,
            })
            .collect();
        if !kinds.is_empty() {
            return format!("incoming({})", kinds.join(", "));
        }
        directions
            .iter()
            .map(|d| d.keyword())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Kind {
    /// A trait and its associated items: methods, constants and types.
    Trait,
    /// The associated functions, methods and constants of a type's own `impl` blocks.
    Inherent,
    /// A free function.
    Function,
    Struct,
    /// An enum and its variants.
    Enum,
    Union,
    /// A free type alias, `type X = ...;`. A reference to it is not one to the aliased
    /// type.
    Type,
    /// A free constant. Associated constants are [`Kind::Trait`] or [`Kind::Inherent`].
    Const,
    Static,
    /// A `macro_rules!` or `macro` definition of the crate.
    Macro,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Trait,
        Kind::Inherent,
        Kind::Function,
        Kind::Struct,
        Kind::Enum,
        Kind::Union,
        Kind::Type,
        Kind::Const,
        Kind::Static,
        Kind::Macro,
    ];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Trait => "trait",
            Self::Inherent => "inherent",
            Self::Function => "fn",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Union => "union",
            Self::Type => "type",
            Self::Const => "const",
            Self::Static => "static",
            Self::Macro => "macro",
        }
    }

    /// What a declaration or a command line may write for a kind: `trait, inherent, ...,
    /// static or macro`.
    pub fn expected() -> String {
        let (last, rest) = Self::ALL.split_last().expect("kinds");
        let rest: Vec<_> = rest.iter().map(|k| k.keyword()).collect();
        format!("{} or {}", rest.join(", "), last.keyword())
    }

    /// Parse the keyword accepted by `incoming(...)`.
    pub fn parse(keyword: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.keyword() == keyword)
    }
}

/// The kind of path a `default(...)` covers. Incoming rules only have local paths.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Domain {
    Local,
    External,
}

impl Domain {
    pub fn of(item: &str) -> Self {
        if crate::path::is_external(item) {
            Self::External
        } else {
            Self::Local
        }
    }

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::External => "external",
        }
    }
}

/// The decision of a `default(...)`, used when no explicit rule of the layer matches.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    Allow,
    Deny,
}

impl Action {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny => "deny",
        }
    }

    pub(crate) fn parse(keyword: &str) -> Option<Self> {
        [Self::Allow, Self::Deny]
            .into_iter()
            .find(|a| a.keyword() == keyword)
    }
}

/// What a declared rule does. `deny_transitive` and `acyclic` are graph constraints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operation {
    Allow,
    /// Allows its targets and denies by default in [`RuleInfo::domains`].
    ///
    /// [`RuleInfo::domains`]: crate::RuleInfo::domains
    AllowOnly,
    Deny,
    /// Denies its targets in the owner and every descendant, ahead of any allow or default.
    Forbid,
    DenyTransitive,
    Acyclic,
    /// `default(...)`: decides paths of [`RuleInfo::domains`] no explicit rule matches.
    ///
    /// [`RuleInfo::domains`]: crate::RuleInfo::domains
    Default(Action),
}

impl Operation {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::AllowOnly => "allow_only",
            Self::Deny => "deny",
            Self::Forbid => "forbid",
            Self::DenyTransitive => "deny_transitive",
            Self::Acyclic => "acyclic",
            Self::Default(_) => "default",
        }
    }

    /// The default this rule sets in its domains, if any.
    pub fn default_action(self) -> Option<Action> {
        match self {
            Self::AllowOnly => Some(Action::Deny),
            Self::Default(action) => Some(action),
            _ => None,
        }
    }

    /// Whether a rule with this operation denies the paths its targets match.
    pub(crate) fn denies(self) -> bool {
        matches!(self, Self::Deny | Self::Forbid | Self::DenyTransitive)
    }
}

/// What a target matches, given its path `P`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Match {
    /// `P`: the path and everything below it.
    Subtree,
    /// `exact(P)`: the path alone. For a module that is the module itself, as in
    /// `use crate::domain;`, and none of its definitions.
    Exact,
    /// `direct(P)`: the definitions made directly in the module `P`, with their
    /// associated items and variants. Neither the module itself nor anything in its
    /// child modules.
    Direct,
}

/// One rule target after `self` and `super` are resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub path: String,
    pub mode: Match,
}

impl Target {
    pub(crate) fn external(&self) -> bool {
        crate::path::is_external(&self.path)
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.mode {
            Match::Subtree => f.write_str(&self.path),
            Match::Exact => write!(f, "exact({})", self.path),
            Match::Direct => write!(f, "direct({})", self.path),
        }
    }
}

/// The parenthesized arguments of a rule as declared, such as `crate::a, ::std` or
/// `local, deny`. A default covering every domain of its direction is `deny`. Pass a
/// subset of the targets to spell only those; a default ignores them.
pub(crate) fn arguments<'a>(
    operation: Operation,
    domains: &[Domain],
    targets: impl IntoIterator<Item = &'a Target>,
) -> String {
    match operation {
        Operation::Default(action) if domains.len() == 2 => action.keyword().into(),
        Operation::Default(action) => format!("{}, {}", domains[0].keyword(), action.keyword()),
        _ => targets
            .into_iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// One rule call, such as `allow_only(crate::a)` or `default(local, deny)`.
pub(crate) fn call<'a>(
    operation: Operation,
    domains: &[Domain],
    targets: impl IntoIterator<Item = &'a Target>,
) -> String {
    format!(
        "{}({})",
        operation.keyword(),
        arguments(operation, domains, targets)
    )
}

/// A rule with its directions, such as `incoming(trait) allow(crate::a)` or `acyclic()`.
pub(crate) fn declaration<'a>(
    directions: &[Direction],
    operation: Operation,
    domains: &[Domain],
    targets: impl IntoIterator<Item = &'a Target>,
) -> String {
    let call = call(operation, domains, targets);
    match Direction::spelling(directions) {
        dirs if dirs.is_empty() => call,
        dirs => format!("{dirs} {call}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(path: &str, mode: Match) -> Target {
        Target {
            path: path.into(),
            mode,
        }
    }

    #[test]
    fn spell_rules_as_declared() {
        let targets = [
            target("crate::a", Match::Subtree),
            target("::std", Match::Exact),
            target("crate::b", Match::Direct),
        ];
        assert_eq!(
            declaration(
                &[Direction::Outgoing],
                Operation::AllowOnly,
                &[Domain::Local, Domain::External],
                &targets
            ),
            "outgoing allow_only(crate::a, exact(::std), direct(crate::b))"
        );
        assert_eq!(
            declaration(
                &[
                    Direction::Classified(Kind::Struct),
                    Direction::Classified(Kind::Enum)
                ],
                Operation::Default(Action::Deny),
                &[Domain::Local],
                &[]
            ),
            "incoming(struct, enum) default(local, deny)"
        );
        assert_eq!(
            declaration(
                &[Direction::Incoming],
                Operation::Default(Action::Allow),
                &[Domain::Local, Domain::External],
                &[]
            ),
            "incoming default(allow)"
        );
        assert_eq!(declaration(&[], Operation::Acyclic, &[], &[]), "acyclic()");
    }

    #[test]
    fn keywords_round_trip() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.keyword()), Some(kind));
        }
        assert_eq!(Kind::parse("mod"), None);
        assert_eq!(Kind::parse("impl"), None);
        assert_eq!(
            Kind::expected(),
            "trait, inherent, fn, struct, enum, union, type, const, static or macro"
        );
        assert_eq!(
            Kind::ALL.map(Kind::keyword),
            [
                "trait", "inherent", "fn", "struct", "enum", "union", "type", "const", "static",
                "macro"
            ]
        );
        assert_eq!(Action::parse("deny"), Some(Action::Deny));
        assert_eq!(Action::parse("forbid"), None);
    }
}
