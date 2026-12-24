[日本語](ja/deny-transitive.md)

# deny_transitive

`deny_transitive(target, ...)` denies both a direct dependency on the target and an indirect dependency that goes through other modules.

```rust
// src/lib.rs or src/main.rs
import_guard::architecture! {
    for(entities) {
        outgoing { deny_transitive(crate::clients); }
    }
}
```

It is a violation when `entities` or one of its descendants can reach `clients` or one of its descendants by following one or more dependencies.
With `entities → vos → clients`, an ordinary `deny(crate::clients)` passes, because the first dependency goes to `vos`.
`deny_transitive(crate::clients)` detects this path.
If a direct `entities → clients` also exists, the shorter path is reported.

- You can write it only in `outgoing`. The targets are local modules or definitions.
  With `exact(crate::clients::Client)`, it looks for paths whose last reference matches that type.
  With `direct(crate::clients)`, it looks for paths whose last reference matches a definition directly in `clients`.
- Every module in the scope of the declaration is a starting point. Re-exports count. For each denied module, one shortest path is reported, with the position of each reference.
- It is independent of the ordinary rules for direct dependencies. Allowing the intermediate module with `allow(crate::vos)` in a child does not lift the denial of reaching the target.
- Paths are searched module by module. The functions that are actually called and the internals of external crates are not traced.
- The last element of the path is not a module but the definition that matched the rule
  (for example `crate::entities -> crate::vos -> crate::clients::Client violates outgoing deny_transitive(crate::clients) at src/lib.rs:4`).
  The position of the reference of each step follows from the next line on. See [Text format](diagnostics.md#text-format).
- You can attach a [`reason`](reason.md). The reason is shown before the steps of the path.
- [`forbid`](forbid.md) has no transitive version. To deny reaching a target, use `deny_transitive`.
- A path can leave and reenter the subtree, so `ineffective_rule` is not reported for `deny_transitive`.
- [`cargo import-guard explain`](cli-explain.md) lists the rule when the referenced path matches a target of a `deny_transitive` of the source module or of one of its ancestors.
