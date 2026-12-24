[日本語](ja/default.md)

# default

```rust
import_guard::architecture! {
    outgoing {
        default(local, deny);
        default(external, allow);
        allow(crate::vos, crate::usecases);
        deny(::std::fs);
    }
    incoming { default(deny); allow(crate::app); }
}
```

`default` is the decision for a path that matches none of the explicit `allow` and `deny` rules of the same layer.
A default is not a pattern. It takes no part in the specificity comparison, and it is always used after the explicit rules.
The example denies the local modules other than `vos` and `usecases`, denies `std::fs`, and allows the other external paths.

| Written | Covers |
|---|---|
| `default(deny)`, `default(allow)` | In `outgoing`, both local and external paths. In `outgoing(kind)`, local definitions. In `incoming`, the source modules |
| `default(local, deny)`, `default(local, allow)` | Local paths |
| `default(external, deny)`, `default(external, allow)` | External paths. You can write it only in `outgoing` without a category |

The source module of `incoming` and `incoming(kind)` is always a module of your own crate, so `default(external, ...)` is a declaration error there.
`outgoing(kind)` also matches only local definitions, so `default(external, ...)` is a declaration error there too.
`default` accepts only the argument forms in the table. The defaults of `incoming` without a category and of each `incoming(kind)` are independent of one another, and so are the defaults of `outgoing` without a category and of each `outgoing(kind)`. The same holds for the defaults of the usage kinds (`implement`, `construct`).

The layer that supplies the default is chosen for each path kind (local or external). For example, when a child has only `default(local, allow)`,
the default of the child allows local paths, and the rules and the default of the parent layer judge external paths.

Declaring different defaults for the same module, the same direction (for `outgoing` and `incoming`, each category separately), and the same path kind is a declaration error.
The error is reported even when no reference exists, and also between rules from separate `architecture!` calls or rules selected by `for(...)`. Repeating the same default is permitted.

## Related

- [`allow_only`](allow-only.md) is shorthand for `default(..., deny)` together with `allow`.
- There is no `default(forbid)`. See [`forbid`](forbid.md).
- You can attach a [`reason`](reason.md) to `default`.
- `unused_allow` does not apply to `default`, and because a `default` has no target, `unknown_target` does not apply either. See [Warnings and strict checks](lints.md).
