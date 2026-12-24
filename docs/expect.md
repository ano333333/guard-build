[日本語](ja/expect.md)

# expect

When references that are really violations still remain, write the exception with `expect` instead of `allow`.
`expect` warns when no reference needs the exception any longer, so you do not forget to remove it.

```rust
import_guard::architecture! {
    outgoing {
        deny(crate::legacy);
        expect(crate::legacy::session, reason = "Allowed until the migration in issue #123 is complete");
    }
}
```

- `allow` is a permanent permission.
- `expect` is an exception that expects a reference to exist that would be a violation without it.

You can write `expect(target, ..., reason = "...")` wherever you can write `allow`: in `outgoing`, in `incoming`, in `outgoing(...)` and `incoming(...)` with categories,
in `incoming(item = ...)`, and in `incoming(deep)`. At least one target is required, and `expect()` is a declaration error. `reason` is optional.

## Decision

The decision treats `expect` the same as `allow`.

- It allows the references that it matches.
- Like `allow`, it takes part in the [specificity comparison](judgment.md#specificity) with a `deny` of the same layer.
  If it is narrower than the `deny`, it is an exception. If it covers the same set or overlaps only in part, it is a declaration error.
- If it overlaps a `forbid`, it is a declaration error. An `expect` cannot lift a `forbid` either.
- It does not lift `deny_transitive` or `acyclic`.

## Fulfillment

An `expect` is "fulfilled" when at least one check (the decision for one reference in one direction) meets both of the following conditions.

1. The `expect` matches the reference, and the result of the check is allowed.
2. When the same check is repeated as if no `expect` existed, the result is denied.

Condition 2 removes every `expect`, not only the one in question. The purpose is that two `expect` rules that cover the same reference both count as fulfilled.

| Situation | Result |
|---|---|
| The parent has `deny(crate::legacy)`, the child has `expect(crate::legacy)`, and a reference exists | Fulfilled |
| The same layer has `allow_only(crate::a)` and `expect(crate::legacy)`, and a reference exists | Fulfilled (without it, the default denies) |
| Nothing denies the reference, but `expect(crate::legacy)` is written, and a reference exists | Unfulfilled (without it, the reference is still not denied) |
| `deny(crate::legacy)` and `expect(crate::legacy::x)`, and no reference to `x` exists | Unfulfilled |
| The same layer has `allow(crate::legacy)` and `expect(crate::legacy)`, a layer above denies, and a reference exists | Unfulfilled (without it, the `allow` still allows) |
| The parent has an `expect`, the child has an `allow` with the same target, and a reference exists | The `expect` of the parent is unfulfilled (the child decides, and the parent is not consulted) |

## Warnings

An unfulfilled `expect` produces the warning `unfulfilled_expect` (see [Warnings and strict checks](lints.md)). With `check_strict` and `--strict`, it is an error.
If the rule has a reason, the next line shows it.

```text
unfulfilled_expect: src/ui/mod.rs:9: expect(crate::legacy::session) in crate::ui: no reference needs this exception
  reason: Allowed until the migration in issue #123 is complete
```

A fulfilled `expect` produces neither a violation nor `unfulfilled_expect`. Warnings about the declaration itself are reported even when the `expect` is fulfilled, for example `unknown_target` when part of the targets does not exist, or `redundant_rule` when the same `expect` is written twice.
`RuleInfo::excused`, which `inspect` returns, is the number of checks in which the `expect` was fulfilled
(0 for rules other than `expect`). When one reference needs the `expect` in several directions, each direction counts.
An `expect` under `for(...)` is judged for each selected module, so the warning is reported for each module that no longer needs the exception.
