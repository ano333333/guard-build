[日本語](ja/allow.md)

# allow

`allow(target, ...)` allows the references that match a target.

```rust
import_guard::architecture! {
    outgoing {
        deny(::std);
        allow(::std::string);
    }
}
```

This example denies references to `std` and allows only `std::string` and everything below it.

## Syntax

- Write `allow(target, ..., reason = "...")`. List paths as the targets. [`reason`](reason.md) is optional.
- You can write `allow` in `outgoing`, in `incoming`, in `outgoing(...)` and `incoming(...)` with categories, in `incoming(item = ...)`, and in `incoming(deep)`.
- A target of `outgoing` is a referenced path. A target of `incoming` is a source module. See [Rule targets](targets.md).

## Decision

- `allow` judges only the references that it matches. It does not restrict a reference that it does not match. To deny the other paths, use [`allow_only`](allow-only.md) or [`default`](default.md).
- Against a [`deny`](deny.md) of the same layer, the specificity of the targets decides which rule wins. The rule whose target covers the narrower set of paths wins. The order in which you write the rules has no effect.
  An `allow` and a `deny` that cover the same set, or that overlap only in part, are a declaration error. See [Specificity](judgment.md#specificity).
- An `allow` of a child lifts a denial that comes from a `deny`, an `allow_only`, or a `default` of the parent. See [Parent rules and child exceptions](judgment.md#parent-rules-and-child-exceptions).
- An `allow` cannot lift a [`forbid`](forbid.md). An `allow` whose target overlaps a `forbid` of the same layer or of an ancestor is a declaration error.
- An `allow` does not lift a violation of [`deny_transitive`](deny-transitive.md) or of [`acyclic`](acyclic.md).

## Warnings

When an `allow(...)` matches no reference in the active configuration, `check` reports it as an `unused_allow` warning.
`check` reports once for each rule, and under `for(...)` once for each selected module. For the other warnings, see [Warnings and strict checks](lints.md).
[Forbid dependencies between sibling modules](for.md#forbid-dependencies-between-sibling-modules) has an example of `for(...)` with `unused_allow`.

A violation does not show the reason of an `allow`. The `unused_allow` warning shows it.

## Related

- To allow a violation that still exists for a limited time, use [`expect`](expect.md) instead of `allow`.
