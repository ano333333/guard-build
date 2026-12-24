[日本語](ja/forbid.md)

# forbid

You can make exceptions to a `deny` with a narrower `allow` of the same layer or with the rules of a child.
`forbid` is a denial that accepts no exception. It applies to the owner and to all of its descendants.

```rust
mod app {
    import_guard::architecture! {
        outgoing { forbid(crate::stores, ::std::fs); }
        incoming { forbid(crate::plugins); }
        incoming(fn) { forbid(crate::ui); }
    }
    mod editor {
        import_guard::architecture! {
            outgoing { default(allow); allow(crate::vos); }
        }
    }
}
```

```mermaid
flowchart LR
    E["app::editor"] -.->|denied by the parent's forbid, before the default| S["stores"]
    E -->|allowed by the child's allow| V["vos"]
    P["plugins"] -.->|denied by forbid| A["app (owner)"]
```

- You can write `forbid` in `outgoing` (local and external paths), in `outgoing(kind)` (local definitions), in `incoming`, and in `incoming(kind)`. You write the targets as for `allow` and `deny`, and you can use `exact`, `*`, and `**`. You can use `direct` only in `outgoing` and `outgoing(kind)`.
- There is no empty `forbid()`, no `default(forbid)`, and no transitive version. To deny reaching a target, use `deny_transitive`.
- The decision looks at the `forbid` rules of the owner and of its ancestors before the explicit rules and the defaults. A match denies the reference, whatever a narrower `allow`, an `allow` of a child, an `allow_only`, or a `default(allow)` says.
  When `forbid` rules of several layers match, the rule of the nearest layer is shown as the decision, and the other rules also count as used.
- Like the other rules, a `forbid` does not apply to a reference that stays inside the subtree of the owner of the `forbid`.
- `incoming` and each `incoming(kind)` are independent. For example, a `forbid` in `incoming(fn)` does not conflict with an `allow` in `incoming` without a category.
  The same holds for `outgoing` and each `outgoing(kind)`.

## Checks at declaration time

The targets of a `forbid` are compared with the targets of the explicit `allow`, `expect`, and `allow_only` rules of the same direction, where the `forbid` is in the same layer as the `allow` or in the layer of an ancestor.
The comparison uses the paths after `for(...)`, `self::`, and `super::` are resolved. If even one path outside the subtree of the owner of the `forbid` matches both, it is a declaration error. The error is reported even when no reference exists.
Narrower, wider, equal, and partly overlapping targets are all conflicts. The error shows the positions of both declarations and an example of an overlapping path.

| Where the `forbid` is | Where the `allow` is | Example | Result |
|---|---|---|---|
| `app` | `app` | `forbid(crate::stores)` and `allow(crate::stores::cache)` | Declaration error |
| `app` | `app::editor` | `forbid(crate::stores)` and `allow_only(crate::stores)` | Declaration error |
| `app` | `app::editor` | `forbid(::std::fs)` and `allow(::std)` | Declaration error (they overlap at `::std::fs`) |
| `app` | `app::editor` | `forbid(crate::plugins::*)` and `incoming { allow(crate::**::extra); }` | Declaration error (`crate::plugins::extra`) |
| `app` | `app::editor` | `forbid(crate::**::secret)` and `allow(crate::app::**)` | Accepted (they overlap only inside `app`) |
| `app::editor` | `app` | `forbid(crate::stores::cache)` and `allow(crate::stores)` | Accepted (the `forbid` of the child wins) |
| `app` | the sibling `web` | `forbid(crate::stores)` and `allow(crate::stores)` | Accepted (the `forbid` does not apply to `web`) |
| `app` | `app` | `forbid(crate::stores)` and `default(allow)` | Accepted (a default is a fallback decision and does not lift the `forbid`) |

When either target is a `direct(...)`, the overlap is not computed from the patterns. It is computed from the definitions of the current configuration and from the local paths that references point to
(the same sets as in the [specificity comparison](judgment.md#specificity)).
If even one of them is defined outside the subtree of the owner of the `forbid` and matches both targets, it is a declaration error,
and the error shows the smallest such path as an example. For example, `forbid(direct(crate::infra))` and `allow(crate::infra::query)` in a child are a declaration error
if `query` is directly in `infra`. While no definition matches both, there is no error.

The specificity comparison of an ordinary `deny` and the exceptions made by the rules of a child do not change. A `forbid` also takes no part in the specificity comparison of `deny`.

## Related

- You can attach a [`reason`](reason.md) to `forbid`.
- An [`expect`](expect.md) cannot lift a `forbid` either. An `expect` that overlaps a `forbid` is a declaration error.
- [How a reference is judged](judgment.md) describes the order of the decision.
