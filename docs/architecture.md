[日本語](ja/architecture.md)

# Writing declarations

You write rules in a call to `import_guard::architecture!` that you place inside a module.
The module that holds the declaration is the owner. The rules apply to the owner and its descendants.

```rust
import_guard::architecture! {
    outgoing { allow_only(crate::vos, crate::usecases); }
    incoming { deny(crate::clients); }
}
```

The macro itself expands to nothing. The `check` function in build.rs or `cargo import-guard check` performs the check (see [Setup and build time](setup.md)).

## Sections

You can write the following sections directly inside `architecture!`.

| Section | Meaning |
|---|---|
| [`outgoing { ... }`](outgoing.md) | Restricts the references that leave the owner, by referenced path |
| [`incoming { ... }`](incoming.md) | Restricts the references to the owner's definitions, by source module |
| [`outgoing(category) { ... }`, `incoming(category) { ... }`](kinds.md) | Restricts only the references whose definition kind or usage kind matches |
| [`incoming(item = target) { ... }`](incoming-item.md) | Restricts only the references to definitions that match the scope |
| [`incoming(deep) { ... }`](incoming-deep.md) | Restricts only the references that name a descendant module of the owner |
| [`for(selector) { ... }`](for.md) | Applies the sections inside it with each selected module as the owner |
| [`acyclic(...)`](acyclic.md) | Forbids dependency cycles inside the owner's subtree |

Inside `for(...)` you can write `outgoing`, `incoming`, and `acyclic`. A nested `for` is a declaration error.

## Operations

You write operations inside the `outgoing` and `incoming` blocks.

| Operation | Where you can write it |
|---|---|
| [`allow`](allow.md), [`deny`](deny.md), [`allow_only`](allow-only.md), [`forbid`](forbid.md), [`expect`](expect.md), [`default`](default.md) | `outgoing`, `incoming`, `outgoing(...)` and `incoming(...)` with a category, `incoming(item = ...)`, `incoming(deep)` |
| [`deny_transitive`](deny-transitive.md) | `outgoing` without a category |

Every operation accepts [`reason = "..."`](reason.md). [Rule targets](targets.md) describes how to write targets.
[How a reference is judged](judgment.md) describes what happens when several rules concern one reference.

## How to read the diagrams

In the diagrams of each article, an arrow points **from the source module to the defining module**. A solid line means allowed, and a dashed line means denied.

## Several declarations

You can write several `architecture!` calls in one module. Rules of the same module and the same direction are judged as one layer, even when they come from separate calls.
A declaration with `#[cfg(...)]` is active only in the configurations that the attribute enables.

## Aliases of the declaration macro

```rust
use import_guard::architecture as arch;
arch! { outgoing { deny(::std::process); } }

mod domain {
    use import_guard::{architecture as rules, other};
    rules! { incoming { deny(crate::ui); } }
}
```

A declaration is a call to `architecture!`, a call whose path ends in `architecture`, or a call to a name that
the same module imports as an alias of `import_guard::architecture`. A grouped `use` also works.
An alias is valid only in its own module. An alias in a child or sibling module, an alias of another crate's `architecture`, and
the other names of the same group are not declarations. The `use` that aliases `architecture` is not counted as a reference.
