//! The rule vocabulary shared by the parser, the layers, the lints and the public API:
//! what a rule checks ([`Direction`] with its [`Side`] and [`Scope`], [`Kind`], [`Usage`],
//! [`Domain`]), what it does ([`Operation`],
//! [`Action`]), what it names ([`Target`]), and how each is spelled in a declaration.

/// Which way a rule looks from its owner: at the references leaving the owner's subtree
/// or at those entering the owner.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Side {
    Outgoing,
    Incoming,
}

impl Side {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Outgoing => "outgoing",
            Self::Incoming => "incoming",
        }
    }
}

/// Which of the references of a [`Side`] a rule checks.
#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Scope {
    /// Every reference: `outgoing { ... }` or `incoming { ... }`.
    All,
    /// The references to one kind of definition: `outgoing(fn)` or `incoming(trait)`.
    Kind(Kind),
    /// The references that use a definition in one way: `incoming(implement)` or
    /// `outgoing(construct)`.
    Usage(Usage),
    /// The references to the definitions a range names: `incoming(item = self::User::new)`.
    /// Only with [`Side::Incoming`]. The range is the targets written after `item =`
    /// with `self`, `super` and `for(...)` resolved and groups expanded, sorted and each
    /// distinct one once; all of them lie in the owner's subtree. Two sections have the
    /// same scope, and so share their layers and inheritance, when their ranges are
    /// equal as such lists.
    Item(Vec<Target>),
    /// The references written through a module below the owner instead of through the
    /// owner itself: `incoming(deep)`. Only with [`Side::Incoming`]. A layer of the
    /// owner `A` applies to a reference only when a module the reference names as
    /// written ([`Reference::named`]) is a proper descendant of `A`.
    ///
    /// [`Reference::named`]: crate::Reference::named
    Deep,
}

impl Scope {
    /// Spelling inside the parentheses of `outgoing(...)` and `incoming(...)`: `fn`,
    /// `implement`, `deep` or `item = crate::a::x, crate::a::y`. None for [`Scope::All`], which
    /// has no parentheses.
    pub fn keyword(&self) -> Option<String> {
        match self {
            Self::All => None,
            Self::Kind(kind) => Some(kind.keyword().to_owned()),
            Self::Usage(usage) => Some(usage.keyword().to_owned()),
            Self::Item(range) => {
                let range: Vec<_> = range.iter().map(ToString::to_string).collect();
                Some(format!("item = {}", range.join(", ")))
            }
            Self::Deep => Some("deep".to_owned()),
        }
    }

    /// Every scope with a plain keyword: the kinds, then the usages, then `deep`.
    pub fn named() -> impl Iterator<Item = Scope> {
        (Kind::ALL.into_iter().map(Scope::Kind))
            .chain(Usage::ALL.into_iter().map(Scope::Usage))
            .chain([Scope::Deep])
    }

    /// Parse a keyword accepted by `outgoing(...)` and `incoming(...)`: a kind of
    /// definition, a kind of usage or `deep` (which only `incoming(...)` takes). Never a
    /// [`Scope::Item`], which is no keyword.
    pub fn parse(keyword: &str) -> Option<Self> {
        Self::named().find(|s| s.keyword().as_deref() == Some(keyword))
    }

    /// What a declaration or a command line may write for a scope: `trait, inherent,
    /// ..., macro, implement, construct or deep`.
    pub fn expected() -> String {
        let keywords: Vec<_> = Self::named().filter_map(|s| s.keyword()).collect();
        let (last, rest) = keywords.split_last().expect("scopes");
        format!("{} or {last}", rest.join(", "))
    }

    /// What kind of thing the scope names, for messages: `kind`, `usage`, `item` or
    /// `deep`. Empty for [`Scope::All`].
    pub(crate) fn noun(&self) -> &'static str {
        match self {
            Self::All => "",
            Self::Kind(_) => "kind",
            Self::Usage(_) => "usage",
            Self::Item(_) => "item",
            Self::Deep => "deep",
        }
    }
}

/// Which references a rule checks: a side and a scope. Each direction is judged by
/// itself, with its own layers, inheritance and specificity; a reference must pass every
/// direction that applies to it.
#[derive(Clone, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Direction {
    pub side: Side,
    pub scope: Scope,
}

impl Direction {
    /// `outgoing { ... }`.
    pub const OUTGOING: Self = Self {
        side: Side::Outgoing,
        scope: Scope::All,
    };
    /// `incoming { ... }`.
    pub const INCOMING: Self = Self {
        side: Side::Incoming,
        scope: Scope::All,
    };

    /// `outgoing(kind) { ... }` or `incoming(kind) { ... }`.
    pub fn kind(side: Side, kind: Kind) -> Self {
        Self {
            side,
            scope: Scope::Kind(kind),
        }
    }

    /// `outgoing(usage) { ... }` or `incoming(usage) { ... }`.
    pub fn usage(side: Side, usage: Usage) -> Self {
        Self {
            side,
            scope: Scope::Usage(usage),
        }
    }

    /// `incoming(item = ...) { ... }` for a resolved range: sorted here, each distinct
    /// target once.
    pub fn item(mut range: Vec<Target>) -> Self {
        range.sort();
        range.dedup();
        Self {
            side: Side::Incoming,
            scope: Scope::Item(range),
        }
    }

    /// `incoming(deep) { ... }`.
    pub const DEEP: Self = Self {
        side: Side::Incoming,
        scope: Scope::Deep,
    };

    /// Whether the direction has a scope narrower than [`Scope::All`].
    pub fn scoped(&self) -> bool {
        self.scope != Scope::All
    }

    // What the scope adds in parentheses, if anything.
    fn argument(&self) -> Option<String> {
        self.scope.keyword()
    }

    /// Spelling used in declarations: `outgoing`, `incoming`, `outgoing(fn)`,
    /// `incoming(trait)`, `incoming(implement)`, `incoming(deep)` or
    /// `incoming(item = crate::a::X)`. A
    /// range of several targets lists them: `incoming(item = crate::a::x, crate::a::y)`.
    pub fn keyword(&self) -> String {
        Self::spelling(std::slice::from_ref(self))
    }

    /// The directions of one rule as declared: `outgoing`, `incoming`,
    /// `outgoing(inherent, fn)`, `incoming(struct, enum)` or
    /// `incoming(item = crate::a::X)`. Empty for `acyclic()`.
    /// Directions of one side are spelled together, in the order given.
    pub fn spelling(directions: &[Direction]) -> String {
        let mut sides: Vec<Side> = vec![];
        for direction in directions {
            if !sides.contains(&direction.side) {
                sides.push(direction.side);
            }
        }
        sides
            .into_iter()
            .map(|side| {
                let arguments: Vec<_> = directions
                    .iter()
                    .filter(|d| d.side == side)
                    .filter_map(|d| d.argument())
                    .collect();
                if arguments.is_empty() {
                    side.keyword().to_owned()
                } else {
                    format!("{}({})", side.keyword(), arguments.join(", "))
                }
            })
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

    /// Parse the keyword of a kind. [`Scope::parse`] also accepts the usages.
    pub fn parse(keyword: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.keyword() == keyword)
    }
}

/// How a reference uses the definition it names, an axis apart from the [`Kind`] of the
/// definition. Most references have no usage: a trait bound, a type annotation, a call.
/// A reference with a usage is still checked by the kind of its definition as well.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub enum Usage {
    /// The trait path of `impl Trait for Type`, also of an unsafe, generic or negative
    /// impl. Not a bound, `dyn Trait`, `impl Trait` in a type, a supertrait, a call of a
    /// trait method, `#[derive(...)]` or an impl a macro expands to.
    Implement,
    /// A path in expression position that makes a value directly: a record expression
    /// of a struct, a union or a variant (`User { id: 1 }`, `User { ..base }`), and the
    /// path expression of a tuple or unit struct or variant, called or not (`Id(1)`,
    /// `Marker`, `map(Id)`). Not a pattern, a type, a factory function such as
    /// `User::new()`, an expression in macro arguments or a record expression that names
    /// a type alias.
    Construct,
}

impl Usage {
    pub const ALL: [Usage; 2] = [Usage::Implement, Usage::Construct];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Implement => "implement",
            Self::Construct => "construct",
        }
    }

    /// Parse the keyword of a usage. [`Scope::parse`] also accepts the kinds.
    pub fn parse(keyword: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|u| u.keyword() == keyword)
    }

    /// The kinds of the definitions a reference with this usage can name: traits for
    /// `implement`; structs, unions and enums (their variants) for `construct`.
    pub fn kinds(self) -> &'static [Kind] {
        match self {
            Self::Implement => &[Kind::Trait],
            Self::Construct => &[Kind::Struct, Kind::Enum, Kind::Union],
        }
    }
}

/// The kind of path a `default(...)` covers. Incoming rules and the `outgoing(...)` rules
/// of a kind or a usage only have local paths.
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
    /// Allows its targets like `allow`, as a temporary exception: it expects a reference
    /// that would be a violation without it, and is reported once there is none. See
    /// [`RuleInfo::excused`].
    ///
    /// [`RuleInfo::excused`]: crate::RuleInfo::excused
    Expect,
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
            Self::Expect => "expect",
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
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

/// One rule target after `self` and `super` are resolved. Ordered by path, then mode.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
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
                &[Direction::OUTGOING],
                Operation::AllowOnly,
                &[Domain::Local, Domain::External],
                &targets
            ),
            "outgoing allow_only(crate::a, exact(::std), direct(crate::b))"
        );
        assert_eq!(
            declaration(
                &[
                    Direction::kind(Side::Incoming, Kind::Struct),
                    Direction::kind(Side::Incoming, Kind::Enum)
                ],
                Operation::Default(Action::Deny),
                &[Domain::Local],
                &[]
            ),
            "incoming(struct, enum) default(local, deny)"
        );
        assert_eq!(
            declaration(
                &[Direction::INCOMING],
                Operation::Default(Action::Allow),
                &[Domain::Local, Domain::External],
                &[]
            ),
            "incoming default(allow)"
        );
        assert_eq!(declaration(&[], Operation::Acyclic, &[], &[]), "acyclic()");
    }

    #[test]
    fn spell_directions_by_side_and_scope() {
        let outgoing = |kind| Direction::kind(Side::Outgoing, kind);
        let incoming = |kind| Direction::kind(Side::Incoming, kind);
        assert_eq!(Direction::OUTGOING.keyword(), "outgoing");
        assert_eq!(Direction::INCOMING.keyword(), "incoming");
        assert_eq!(outgoing(Kind::Function).keyword(), "outgoing(fn)");
        assert_eq!(incoming(Kind::Trait).keyword(), "incoming(trait)");
        assert_eq!(
            Direction::spelling(&[outgoing(Kind::Inherent), outgoing(Kind::Function)]),
            "outgoing(inherent, fn)"
        );
        assert_eq!(
            Direction::spelling(&[incoming(Kind::Struct), incoming(Kind::Enum)]),
            "incoming(struct, enum)"
        );
        assert_eq!(
            Direction::usage(Side::Incoming, Usage::Implement).keyword(),
            "incoming(implement)"
        );
        assert_eq!(
            Direction::spelling(&[
                incoming(Kind::Trait),
                Direction::usage(Side::Incoming, Usage::Implement)
            ]),
            "incoming(trait, implement)"
        );
        assert_eq!(
            Direction::usage(Side::Outgoing, Usage::Construct).keyword(),
            "outgoing(construct)"
        );
        let range = Direction::item(vec![
            target("crate::a::y", Match::Subtree),
            target("crate::a::x", Match::Exact),
            target("crate::a::y", Match::Subtree),
        ]);
        assert_eq!(
            range.keyword(),
            "incoming(item = exact(crate::a::x), crate::a::y)"
        );
        assert!(range.scoped());
        assert_eq!(range.scope.noun(), "item");
        assert_eq!(Direction::spelling(&[]), "");
        assert!(outgoing(Kind::Function).scoped());
        assert!(!Direction::OUTGOING.scoped());
    }

    #[test]
    fn keywords_round_trip() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.keyword()), Some(kind));
        }
        assert_eq!(Kind::parse("mod"), None);
        assert_eq!(Kind::parse("impl"), None);
        assert_eq!(Kind::parse("implement"), None);
        for usage in Usage::ALL {
            assert_eq!(Usage::parse(usage.keyword()), Some(usage));
            assert_eq!(Scope::parse(usage.keyword()), Some(Scope::Usage(usage)));
        }
        assert_eq!(Usage::ALL.map(Usage::keyword), ["implement", "construct"]);
        assert_eq!(Scope::parse("fn"), Some(Scope::Kind(Kind::Function)));
        assert_eq!(Scope::parse("impl"), None);
        assert_eq!(Scope::parse(""), None);
        assert_eq!(
            Scope::expected(),
            "trait, inherent, fn, struct, enum, union, type, const, static, macro, implement, \
             construct or deep"
        );
        assert_eq!(Scope::parse("deep"), Some(Scope::Deep));
        assert_eq!(Direction::DEEP.keyword(), "incoming(deep)");
        assert_eq!(
            Direction::spelling(&[
                Direction::DEEP,
                Direction::usage(Side::Incoming, Usage::Construct)
            ]),
            "incoming(deep, construct)"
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
