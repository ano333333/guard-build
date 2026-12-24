[日本語](ja/for.md)

# for(...)

`for(selector) { ... }` applies the sections inside it with each module that matches the selector as the owner.

```rust
import_guard::architecture! {
    for(**::widget) {
        outgoing { deny(crate::platform, crate::usecases, ::println); }
    }
    for(**::focus_state) {
        outgoing { deny(crate::stores, exact(super::widget::*::new)); }
    }
}
```

`for` selects the modules that match a module path relative to the place of the declaration.
`*` matches exactly one segment, and `**` matches zero or more segments. `self` and `super` are resolved
from each selected module, and the rules are inherited by its descendants, as with an ordinary declaration.
You can also use wildcards in rule targets.

- Inside `for(...)` you can write `outgoing`, `incoming` (also with parentheses), and `acyclic`. A nested `for` is a declaration error.
- When the selector matches no module, the warning [`unmatched_selector`](lints.md) is reported.
- A rule that `for(...)` expands to several modules shows the same position in the diagnostics of every module. The position of `for(...)` itself is the `for` keyword.

When an `allow(...)` matches no reference in the active configuration, `check` reports it as an `unused_allow` warning.
`check` reports once for each rule, and under `for(...)` once for each selected module. For the other warnings, see [Warnings and strict checks](lints.md).

## Forbid dependencies between sibling modules

Combining `for(*)` with `super::*` forbids modules that have the same parent from depending on one another.
An example is the policy that each feature under `features` may use `shared` but must not use another feature directly.

```rust
// features/mod.rs
import_guard::architecture! {
    for(*) {
        outgoing {
            deny(super::*, reason = "Features do not depend on each other directly. Put shared code in shared.");
        }
    }
}
```

```mermaid
flowchart TD
    A["features::auth"] --> S["shared"]
    B["features::billing"] --> S
    C["features::profile"] --> S
    A -. denied .-> B
    B -. denied .-> C
    C -. denied .-> A
```

The dashed lines in the diagram are examples. A reference from any feature to any other feature is denied.

- `for(*)` selects each child module of `features` (`auth`, `billing`, `profile`).
  `super::*` is resolved from the selected module, so it is `crate::features::*` for every child.
- A rule does not apply to a reference that stays inside the subtree of the owner. `deny(crate::features::*)` applied to `auth` does not restrict `auth` itself and what is below it
  (such as `auth::a` to `auth::b`). It denies only references to the other features.
- The rule is inherited by the descendants, so a reference from `auth::b` to `crate::features::profile` is also a violation.
- `crate::features::*` is one name directly in `features` and everything below it. It does not match the module `features` itself (`use crate::features;`)
  or `crate::shared`.

| Reference | Decision |
|---|---|
| `features::auth` → `crate::features::billing::Invoice` | Violation |
| `features::auth::b` → `crate::features::profile::load` | Violation |
| `features::auth` → `crate::shared::Clock` | Allowed |
| `features::auth::a` → `features::auth::b::help` | Allowed (inside the subtree of `auth`) |
| `features::auth` → `crate::features::Registry` | Violation (see below) |

```text
src/features/mod.rs:26: crate::features::auth -> crate::features::billing::Invoice violates outgoing deny(crate::features::*) at src/features/mod.rs:4
  reason: Features do not depend on each other directly. Put shared code in shared.
```

`crate::features::*` also matches the items defined directly in `features/mod.rs` (`crate::features::Registry` and its associated items).
To allow them, add `allow(direct(super));` to the same `outgoing`.
`direct(super)` points only at the definitions directly in `features` and is more specific than `deny(super::*)`, so it does not cause a conflict declaration error.

```rust
// features/mod.rs
import_guard::architecture! {
    for(*) {
        outgoing {
            deny(super::*, reason = "Features do not depend on each other directly. Put shared code in shared.");
            allow(direct(super));
        }
    }
}
```

Whether an `allow` under `for(...)` is used is determined for each selected module. When a feature does not use the definitions directly in `features`,
the warning `unused_allow: ...: unused allow(direct(crate::features)) in crate::features::profile` is reported for that feature.
To avoid the warning, select only the features that need the permission, as in `for({auth, billing}) { outgoing { allow(direct(super)); } }`.

## Select several modules

```rust
import_guard::architecture! {
    for({components, widgets, stores, usecases, entities, vos}) {
        outgoing { deny(::tokio, ::std::fs, ::image); }
    }
    for({components, widgets}::**::{widget, panel}) {
        outgoing { deny(::println); }
    }
}
```

`{...}` in `for(...)` is a group that lists alternatives. You can write it at any segment of the path, and a path can follow it.
Inside a group you can write paths and nested groups, as in `infra::{db, cache::{hot, cold}}`.
The path of `for(...)` is relative to the place of the declaration. Starting it with `crate`, `self`, `super`, or `::` is a declaration error.
The same holds for a path inside a group. A `self` that stands alone inside a group stands for the path up to the group, as in rule targets.
`for(...)` selects the modules that match any of the globs that the groups expand to.
`unmatched_selector` is reported only when none of the expanded globs matches.

For groups in rule targets, see [Rule targets](targets.md#groups).

## Rule priority

The priority of a rule is determined relative to the module that `for` selects.
Several rules that select the same module and the rules written directly in that module are compared in the same layer.
In the `for({components, widgets, stores, usecases, entities, vos})` example above, if you write `outgoing { allow(exact(::image::DynamicImage)); }` in `stores::terminal_image`,
the permission of the child wins. The denial of the parent still applies to the other types of image.
