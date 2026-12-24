[日本語](ja/judgment.md)

# How a reference is judged

This article describes which rule decides when several rules concern one reference.

## Order of checks

One reference goes through the following checks. If any one of them denies it, the reference is a violation.

| Check | Where the layers start | Condition |
|---|---|---|
| `outgoing` | Source module | Qualifiers (the `User` of `User::new()`) are excluded |
| `incoming` | Defining module | The definition is local. Qualifiers are excluded |
| `outgoing(kind)` | Source module | The definition kind of the referenced definition matches |
| `incoming(kind)` | Defining module | The definition kind of the referenced definition matches |
| `outgoing(usage kind)` | Source module | The usage kind of the reference matches |
| `incoming(usage kind)` | Defining module | The usage kind of the reference matches |
| `incoming(item = ...)` | Defining module | The referenced definition matches the scope. One check for each matching scope |
| `incoming(deep)` | Defining module | The reference is deep for one of the owners of `incoming(deep)` (the defining module or one of its ancestors) |

```mermaid
flowchart TD
    O{"Does outgoing of the source module deny it?"} -->|yes| N["Denied"]
    O -->|no| I{"Does incoming of the defining module deny it?"}
    I -->|yes| N
    I -->|no| OK{"Does outgoing of the matching kind, of the source module, deny it?"}
    OK -->|yes| N
    OK -->|no| K{"Does incoming of the matching kind, of the defining module, deny it?"}
    K -->|yes| N
    K -->|no| OU{"Does outgoing of the matching usage kind, of the source module, deny it?"}
    OU -->|yes| N
    OU -->|no| U{"Does incoming of the matching usage kind, of the defining module, deny it?"}
    U -->|yes| N
    U -->|no| R{"Does any incoming(item = ...) of the defining module whose scope matches the referenced definition deny it?"}
    R -->|yes| N
    R -->|no| D{"Does incoming(deep) of the defining module or an ancestor deny the deep reference?"}
    D -->|yes| N
    D -->|no| Y["Allowed"]
```

Only a reference that is an `implement` or a `construct` goes through the usage kind checks.
A reference to an external path has no definition kind, no usage kind, and no defining module, so only `outgoing` without a category judges it.
Violations are reported for each check. If several checks deny one reference, a diagnostic appears for each of the rules.
`incoming(item = ...)` checks every scope that matches the referenced definition, among the scopes declared by the defining module and its ancestors (except those whose subtree contains the source module).
`Reference::checks` holds the results in this order. The scope checks are sorted lexicographically by the displayed scope, and the `incoming(deep)` check is last.

## Order of layers

In each direction, the [`forbid`](forbid.md) rules of the owner and its ancestors are examined first. If one matches, the reference is denied.
Next, the rules are examined from child to parent, and the first layer that decides to allow or deny is used.
Within one layer, the explicit `allow` and `deny` rules are compared first, and the rule whose set of target paths is narrower wins.
If none matches, the [default](default.md) of that layer is used. If the layer has no default, the parent layer is examined.
If no layer decides, the reference is allowed.

## Subtree exemption

The rules of an owner do not apply to a reference that stays inside the subtree of that owner.

- For `outgoing`, this is a reference whose referenced path is inside the owner's subtree. For `incoming`, this is a reference whose source module is inside the owner's subtree.
- The rules of each owner are judged separately. The rules of `ui` do not apply to a reference from `ui::editor` to `ui::panel`, but the rules of `ui::editor` do.
- `forbid`, `incoming(item = ...)`, and `incoming(deep)` have the same exemption.
- References inside one module are not checked, wherever the declaration is.
- A rule whose targets are all inside the subtree has no effect and produces the [`ineffective_rule`](lints.md) warning.

## Parent rules and child exceptions

```rust
mod ui {
    import_guard::architecture! {
        outgoing { deny(::std::fs, ::println, crate::stores); }
    }
    mod editor {
        import_guard::architecture! {
            outgoing {
                allow(::std::fs::read, super::super::stores::Draft);
                deny(exact(crate::stores::Draft::new));
            }
        }
    }
}
```

In the example above, `editor` is allowed only to read files. The parent's deny still applies to writing.

```mermaid
flowchart LR
    E["ui::editor"] -->|allowed by the child's allow| R["std::fs::read"]
    E -.->|denied by the parent's deny| W["std::fs::write"]
    E -->|allowed by the child's allow| D["stores::Draft"]
    E -.->|the more specific deny wins| N["stores::Draft::new"]
```

`allow` and `deny` decide only when they match.
`allow_only` and `default` restrict only the kinds of path (local or external) that they name.
For example, `allow_only(crate::vos)` does not restrict references to external paths, and `allow_only(::std)` does not restrict local references.
An empty `allow_only()` in `outgoing` denies all local references that cross the boundary and all references to external paths (the same as `default(deny)`).
If you add `outgoing { default(local, allow); }` to the child `editor`, the local references that match no explicit rule of the child are
allowed by the child's default, not denied by the parent's `deny(crate::stores)`. External paths are still judged by the parent's rules.

## Specificity

```rust
import_guard::architecture! {
    outgoing {
        deny(::std);
        allow(::std::string);
        deny(exact(::std::string::String::new));
    }
}
```

This example denies `std::fs::read` and allows `std::string::String`.
Among its associated functions, `String::new` matches an even narrower deny rule.
The order in which you write the rules does not affect the decision.

The explicit allows and denies of the same module and the same direction are compared for each target path.
The allows include each argument of `allow_only`. When every path that matches one target
also matches the other, and the reverse does not hold, the former is more specific.
The comparison uses the whole set of paths that a pattern represents. A pattern normally includes descendants, and `exact` stops matching at the last segment.

| Allow | Deny | Result |
|---|---|---|
| `::std::string` | `::std` | Allows `string` and below |
| `crate::stores` | `crate::stores::store` | Denies `store` and below |
| `crate::ui::*::widget` | `crate::ui::**::widget` | Allows `widget` and below with exactly one segment between |
| `crate::x` | `crate::x::**` | Declaration error, because the sets are the same |
| `crate::**::widget` | `crate::ui::**` | Declaration error, because the sets only partly overlap |

The last example conflicts at `crate::ui::widget`. If you narrow the allow to `crate::ui::**::widget`,
it becomes a subset of the deny. Conflicts are reported for the declarations that are active in the current configuration, even without an actual reference.

What `direct(...)` matches depends on where modules end and definitions begin.
A comparison that involves `direct` therefore uses the modules and definitions of the current configuration, and not only the patterns.

- Two targets `direct(P)` and `direct(Q)` are compared like `exact(P)` and `exact(Q)`, with P and Q as module patterns.
- For `direct(P)` and a target Q that is not `direct`, `direct(P)` is more specific if Q contains the whole subtree of P.
  Otherwise, the comparison uses the sets of modules and definitions of the current configuration that match each target.
  If the sets have nothing in common, there is no conflict. If the set of Q is contained in the set of `direct(P)` (including when the sets are equal), Q is more specific.
  If the set of `direct(P)` is properly contained in the set of Q, `direct(P)` is more specific.
  Any other case is a declaration error, and the smallest path that matches both is shown as an example.

| Allow | Deny | Result |
|---|---|---|
| `direct(crate::domain)` | `crate::domain` | Allows the definitions directly in `domain`. `domain` itself and everything under its child modules are denied |
| `direct(crate::domain)` | `crate::domain::User` | Denies `User` and its associated items. The other definitions directly in `domain` are allowed |
| `direct(crate::domain)` | `crate::domain::sub` | No overlap (`sub` is a child module) |
| `direct(crate::**)` | `crate::**::sub` | Declaration error if they partly overlap (for example the definition `crate::domain::sub::f` directly in `sub`) |

In the second row, `User` and its associated items are all among the definitions directly in `domain`, so the deny is more specific.
The result depends on which definitions exist, so the comparison can change when cfg changes the definitions.
The sets used in the comparison consist of the modules, the list of definitions (declarations directly in a module, macros, trait items, enum variants, and
inherent associated items, including the items of an `impl` written inside a block), and the local paths that the references of the current configuration point at.
The last are paths that go through a re-export and are not in the list of definitions, such as `crate::facade::User::NAME` written inside a macro argument.
Rules judge such paths as well, so the comparison includes them. For example, with `deny(direct(crate::facade))` and
`allow(crate::facade::User::NAME)`, the `allow` is more specific if a reference to this path exists (the overlap check with `forbid` works the same way).
For this reason, and only in comparisons that involve `direct`, adding a reference can change the result.
Rules with the same decision and rules that do not intersect do not conflict.

`forbid`, `deny_transitive`, and `acyclic` are outside this precedence.
