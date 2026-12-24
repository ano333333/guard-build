[日本語](ja/deny.md)

# deny

`deny(target, ...)` denies the references that match a target.

```rust
import_guard::architecture! {
    outgoing { deny(crate::stores, ::std::fs); }
    incoming { deny(crate::clients); }
}
```

This example denies references from the owner to `stores` and to `std::fs`, and denies references from `clients` to the owner.

## Syntax

- Write `deny(target, ..., reason = "...")`. List paths as the targets. [`reason`](reason.md) is optional.
- You can write `deny` in `outgoing`, in `incoming`, in `outgoing(...)` and `incoming(...)` with categories, in `incoming(item = ...)`, and in `incoming(deep)`.
- A target of `outgoing` is a referenced path. A target of `incoming` is a source module. See [Rule targets](targets.md).

## Decision

- `deny` judges only the references that it matches.
- You can make exceptions to a `deny`. A narrower [`allow`](allow.md), a narrower argument of `allow_only`, or a narrower [`expect`](expect.md) of the same layer allows the references that match its target
  (see [Specificity](judgment.md#specificity)). An `allow` in the declaration of a child also lifts the `deny` of the parent (see [Parent rules and child exceptions](judgment.md#parent-rules-and-child-exceptions)).
- For a denial that accepts no exception, use [`forbid`](forbid.md).
- `deny` denies direct references. To also deny reaching the target through other modules, use [`deny_transitive`](deny-transitive.md).
- A `deny` of a target that exists but that nothing uses is a normal declaration. It produces no warning.

A violation is reported in the following form. If the rule has a [`reason`](reason.md), the next line shows it.

```text
src/widgets/editor.rs:24: crate::widgets::editor -> crate::stores::Store violates outgoing deny(crate::stores) at src/widgets/mod.rs:8
  reason: State changes from the UI go through a Request
```
