[日本語](README.ja.md)

# import-guard

import-guard lets you declare which modules of a Rust crate may refer to which other modules, and reports the violations.
You write the rules in each module with the `architecture!` macro. Either build.rs or `cargo import-guard check` runs the check, on stable Rust.
The project is a prototype.

## Setup

Get this repository and add it to the crate you want to check as path dependencies.

```toml
[dependencies]
import-guard = { path = "../import-guard" }

[build-dependencies]
import-guard-build = { path = "../import-guard/import-guard-build" }
```

Call the check from build.rs.

```rust
fn main() {
    import_guard_build::check("src/lib.rs");
}
```

A violation fails the build. The [demo](demo/) crate is a working example.

You can also check without build.rs. Install the CLI once and run the check together with `cargo check`. With this method you do not need the build dependency import-guard-build.

```sh
cargo install --path cargo-import-guard
cargo import-guard check
```

[Setup and build time](docs/setup.md) compares the two methods and gives measured build times.

## Examples

Put a declaration at the top of a module. Its rules apply to that module and to its descendants.

### Fix the direction of dependencies between layers

```rust
// src/requests.rs
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
    incoming { deny(crate::clients); }
}
```

The only other modules of the crate that `requests` may refer to are `vos` and `usecases`. `clients` may not refer to anything that `requests` defines.

Used here: [`outgoing`](docs/outgoing.md), [`allow_only`](docs/allow-only.md), [`incoming`](docs/incoming.md), [`deny`](docs/deny.md)

### Give a reason for a ban that has no exceptions

```rust
// src/ui/mod.rs
import_guard::architecture! {
    outgoing {
        forbid(::reqwest, ::hyper, reason = "Only the clients layer makes HTTP calls");
    }
}
```

`ui` and its descendants may not refer to `reqwest` or `hyper`. An `allow` in a descendant module cannot lift the ban. The line after a violation shows the reason.

Used here: [`outgoing`](docs/outgoing.md), [`forbid`](docs/forbid.md), [`reason`](docs/reason.md)

### Forbid dependencies between sibling modules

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

No child module of `features` may refer to another child module. Each of them may refer to `crate::shared`. A violation is reported like this:

```text
src/features/mod.rs:26: crate::features::auth -> crate::features::billing::Invoice violates outgoing deny(crate::features::*) at src/features/mod.rs:4
  reason: Features do not depend on each other directly. Put shared code in shared.
```

Used here: [`for(...)`](docs/for.md), [`outgoing`](docs/outgoing.md), [`deny`](docs/deny.md), [`super::*`](docs/targets.md), [`reason`](docs/reason.md)

### Make other modules go through the public entry

```rust
mod domain {
    import_guard::architecture! {
        incoming(deep) {
            allow_only(crate::service, reason = "Import domain types from crate::domain");
        }
    }
    pub mod internal { pub struct User; }
    pub use internal::User;
}
```

Every module except `service` may write `crate::domain::User`, but not `crate::domain::internal::User`.

Used here: [`incoming(deep)`](docs/incoming-deep.md), [`allow_only`](docs/allow-only.md), [`reason`](docs/reason.md)

### Forbid cycles between layers

```rust
// src/lib.rs
import_guard::architecture! {
    acyclic(depth = 1);
}
```

Each module directly under the crate root is one unit, and a dependency cycle between units is a violation. If `a::one` refers to `b::one` and `b::two` refers to `a::two`, the check fails.

Used here: [`acyclic`](docs/acyclic.md)

## Where to go next

- The [documentation index](docs/README.md) lists every section, operation, and rule of judgment.
- [How a reference is judged](docs/judgment.md) explains what happens when several rules apply to one reference.
- [`cargo import-guard graph`](docs/cli-graph.md) draws the rules and the references. [`cargo import-guard explain`](docs/cli-explain.md) shows why one reference is allowed or denied. [`cargo import-guard diff`](docs/cli-diff.md) reports where a change loosened the constraints.
- The analysis cannot read every reference. Read [What is analyzed and its limits](docs/analysis.md).
- To work on import-guard itself, read [CONTRIBUTING.md](CONTRIBUTING.md).
