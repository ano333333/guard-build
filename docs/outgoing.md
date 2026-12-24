[日本語](ja/outgoing.md)

# outgoing

`outgoing { ... }` restricts the references that the owner and its descendants write, by referenced path.

```rust
// src/requests.rs
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
}
```

`allow_only(crate::vos, crate::usecases)` allows references to the two named modules and their descendants.
This rule does not restrict external paths.

```mermaid
flowchart LR
    R["requests (owner)"] -->|allowed| V["vos"]
    R -->|allowed| U["usecases"]
    R -.->|denied| S["stores"]
    R -->|allowed, outside the rule| F["std::fs"]
```

An arrow points from the source module to the defining module. A solid line means allowed, and a dashed line means denied.

## Operations you can write

- You can write [`allow`](allow.md), [`deny`](deny.md), [`allow_only`](allow-only.md), [`forbid`](forbid.md), [`expect`](expect.md), [`default`](default.md), and [`deny_transitive`](deny-transitive.md).
- A target is a referenced path. You can write both local paths and external paths. `exact(...)`, `direct(...)`, `*`, `**`, and groups also work (see [Rule targets](targets.md)).

## Decision

- A rule applies to the references whose source module is in the owner's subtree. Descendant modules inherit the rule, and a child's declaration can make exceptions (see [How a reference is judged](judgment.md)).
- A local reference is matched by the path of the definition and by the defining module. A reference written with a re-exported name is also judged by the path in the defining module.
- A rule does not apply to a reference that stays inside the owner's subtree (see [Subtree exemption](judgment.md#subtree-exemption)).
- `outgoing` without a category does not check qualifiers such as the `User` of `User::new()`. [`outgoing(kind)`](kinds.md#categories-on-outgoing) checks qualifiers.
- A violation is reported as `reference location: source module -> referenced path violates outgoing rule at rule location` (see [Diagnostics and the library API](diagnostics.md)).

## outgoing with a category

When you write a category in parentheses, as in `outgoing(fn) { ... }` or `outgoing(construct) { ... }`, the block restricts only the references of that definition kind or usage kind.
[Categories](kinds.md#categories-on-outgoing) describes the syntax and the decision.

- `outgoing` without a category and each `outgoing(category)` are judged independently, and all of them must allow the reference.
- `outgoing(item = ...)` is a declaration error. In `outgoing` the rule target itself points at a definition, so write `outgoing { deny(exact(crate::domain::User::new)); }`.
- `outgoing(deep)` is a declaration error (see [`incoming(deep)`](incoming-deep.md)).

## Related

- To restrict the source modules from the defining side, use [`incoming`](incoming.md).
- To forbid indirect dependencies as well, use [`deny_transitive`](deny-transitive.md).
