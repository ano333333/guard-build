[日本語](ja/incoming.md)

# incoming

`incoming { ... }` restricts the references to what the owner and its descendants define, by source module.

```rust
// src/requests.rs
import_guard::architecture! {
    incoming { deny(crate::clients); }
}
```

`deny(crate::clients)` denies references from `clients` and its descendants.
The rule applies even when the reference uses a re-exported name, as long as the defining module is `requests`.

```mermaid
flowchart LR
    C["clients"] -.->|denied| R["requests (owner)"]
    A["app"] -->|allowed| R
```

An arrow points from the source module to the defining module. A solid line means allowed, and a dashed line means denied.

The same rules apply to a plain `use`, `pub use`, and `pub(crate) use`.
For example, `clients` can neither use nor re-export a type of `requests`.
The restrictions of Rust visibility continue to apply.

## Operations you can write

- You can write [`allow`](allow.md), [`deny`](deny.md), [`allow_only`](allow-only.md), [`forbid`](forbid.md), [`expect`](expect.md), and [`default`](default.md). You cannot write [`deny_transitive`](deny-transitive.md).
- A target is a source module. You can use `exact(...)`, `*`, `**`, and groups (see [Rule targets](targets.md)).
- Because a target of `incoming` is a source module, `direct(...)` is a declaration error.
- Because a source module is always a module of your own crate, `default(external, ...)` is a declaration error. A rule whose target is an external path matches nothing and produces the [`ineffective_rule`](lints.md) warning.

## Decision

- A rule applies to the references whose defining module is in the owner's subtree. The definitions of descendant modules inherit the rule, and a child's declaration can make exceptions (see [How a reference is judged](judgment.md)).
- A rule does not apply to a reference whose source module is inside the owner's subtree (see [Subtree exemption](judgment.md#subtree-exemption)).
- `incoming` without a category does not check qualifiers such as the `User` of `User::new()`.
- A violation is reported as `reference location: source module -> referenced path violates incoming rule at rule location` (see [Diagnostics and the library API](diagnostics.md)).

## incoming with parentheses

With parentheses, a block restricts only some of the references.

| Syntax | References that it restricts | Article |
|---|---|---|
| `incoming(trait) { ... }` and the other kinds | References whose definition kind matches | [Categories](kinds.md#definition-kinds) |
| `incoming(implement) { ... }`, `incoming(construct) { ... }` | References whose usage kind matches | [Categories](kinds.md#usage-kinds) |
| `incoming(item = target) { ... }` | References to definitions that match the scope | [`incoming(item = ...)`](incoming-item.md) |
| `incoming(deep) { ... }` | References that name a descendant module of the owner | [`incoming(deep)`](incoming-deep.md) |

`incoming` without a category and each block with parentheses are judged independently, and all of them must allow the reference.

## Related

- To restrict the referenced paths from the using side, use [`outgoing`](outgoing.md).
