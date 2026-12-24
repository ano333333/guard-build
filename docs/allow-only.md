[日本語](ja/allow-only.md)

# allow_only

`allow_only(target, ...)` allows the listed targets and denies the other paths of the same path kind as the targets.

```rust
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
}
```

This example allows references to `vos`, to `usecases`, and to their descendants, and denies references to the other local modules. It does not restrict external paths.

## Shorthand for a default

`allow_only(a, b)` is shorthand for `allow(a, b)` together with a `default(..., deny)` for each path kind that the targets contain.

| Written | Same meaning |
|---|---|
| `allow_only(crate::vos)` | `default(local, deny); allow(crate::vos);` |
| `allow_only(::std)` | `default(external, deny); allow(::std);` |
| `allow_only(crate::vos, ::std)` | `default(deny); allow(crate::vos, ::std);` |
| `allow_only()` | `default(deny);` (In `outgoing`, this also denies external paths. In `outgoing(kind)`, it covers only local definitions. In `incoming`, it covers the source modules.) |

Therefore `allow_only(a); allow_only(b);` and `allow_only(a); allow(b);` allow both `a` and `b`, whatever the order of the rules and however you split the declarations.
An explicit `default(..., allow)` for the same path kind conflicts with the `deny` of the shorthand and is a declaration error.
The `rules` view and `inspect` show the rule under the name `allow_only`, and count the references that it denies as outside its targets as decisions of that rule.

## Path kinds that it restricts

`allow_only` and `default` restrict only the path kinds that you specify.
For example, `allow_only(crate::vos)` does not restrict references to external paths, and `allow_only(::std)` does not restrict local references.
An empty `allow_only()` in `outgoing` denies every local reference that crosses the boundary and every reference to an external path, the same as `default(deny)`.

## Syntax and decision

- Write `allow_only(target, ..., reason = "...")`. You can also write `allow_only()` and `allow_only(reason = "...")`, which have no target.
- You can write `allow_only` in `outgoing`, in `incoming`, in `outgoing(...)` and `incoming(...)` with categories, in `incoming(item = ...)`, and in `incoming(deep)`.
- Like the targets of `allow`, its arguments take part in the [specificity comparison](judgment.md#specificity) with a `deny` of the same layer.
- An `allow` in the declaration of a child allows a reference that the `allow_only` of the parent denies as outside its targets. See [Parent rules and child exceptions](judgment.md#parent-rules-and-child-exceptions).
- `unused_allow` does not apply to `allow_only`. Several `allow_only` rules form a union, so `redundant_rule` is not reported when their targets do not intersect.
- An `allow_only` that sets a default for no path kind at all produces an [`ineffective_rule`](lints.md) warning.
  The cases are an `allow_only` at the crate root that has only local targets, and an `allow_only` in `incoming` or in `outgoing(kind)` that has only external targets.
