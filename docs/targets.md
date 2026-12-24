[日本語](ja/targets.md)

# Rule targets

A path that you write as an argument of an operation is a target. A target of `outgoing` is a referenced path. A target of `incoming` is a source module.
The scope of `incoming(item = ...)` and the targets of `deny_transitive` use the same syntax.

## Path syntax

A path starts with `crate::`, with `self::` or `super::` relative to the place of the declaration, or with `::` for an external path.
You can combine the ends of several paths with `{...}`, as in `use` (see [Groups](targets.md#groups)).
A module or a type includes everything below it. `exact(...)` matches the path exactly, and `direct(...)` stands for the definitions directly in a module.

| Written | Matches |
|---|---|
| `crate::domain` | `domain` and everything below it |
| `exact(crate::domain)` | The module `domain` itself (`use crate::domain;` and the like) |
| `direct(crate::domain)` | The definitions made directly in `domain`, with their associated items and variants |
| `exact(crate::domain::User)` | The type `User` itself, without its associated functions and other associated items |
| `crate::domain::User::*` | The associated items of `User` |
| `exact(crate::domain::User::new)` | `new` itself |

Everything that matches `crate::domain` falls into exactly one of three parts: `exact(crate::domain)`, `direct(crate::domain)`, and what is below the child modules.

## Wildcards

`*` matches exactly one path segment. `**` matches zero or more segments.

| Written | Matches |
|---|---|
| `crate::features::*` | One name directly in `features`, and everything below it. It does not match `features` itself |
| `crate::ui::*::widget` | A `widget` with one segment in between, and everything below it |
| `crate::ui::**::widget` | A `widget` with zero or more segments in between, and everything below it |
| `crate::x::**` | The same set as `crate::x` |

## exact and direct

`exact(...)` matches the path exactly and does not include what is below it. `direct(...)` stands for the definitions directly in a module.

- `direct(M)` does not match M itself, the child modules of M, or the definitions inside the child modules.
  It matches the associated items (`M::User::new`) and the variants of the types directly in M.
- You can write `*`, `**`, and groups inside `direct`. `direct(crate::*)` is the definitions directly in each top-level module.
  The pattern is matched against modules, so `direct(crate::domain::User)`, which points at a type, matches nothing.
- `direct` points at definitions, so you can write it only in `allow`, `expect`, `allow_only`, `deny`, and `forbid` of `outgoing` and `outgoing(kind)`, and in `deny_transitive`.
  A target of `incoming` is a source module, so `direct(...)` in `incoming` is a declaration error.
- The module structure of external crates is not loaded, so an external path such as `direct(::std::fs)` is also a declaration error.
- For a rule that contains `direct`, the [specificity comparison](judgment.md#specificity) and the check for overlap with a `forbid` use the modules and definitions of the current configuration.

## Groups

Rule targets also accept the same groups as `use`.

```rust
import_guard::architecture! {
    outgoing {
        deny(
            crate::infra::{db, http, filesystem},
            ::std::{fs, net, process},
            ::tokio::{fs, net},
        );
        allow_only(crate::{
            domain::{entities, value_objects},
            application::ports,
            shared,
        });
    }
}
```

- In a target, a group can stand only at the end of the path. `crate::{a, b}::c` is a declaration error.
- A group needs a prefix before it (`crate`, `self`, `super`, or `::`). You can write `::{std, tokio}`,
  but `{crate::a, ::std}` is a declaration error. A path inside a group cannot start with `crate`, `super`, or `::`.
- `self` inside a group stands for the path up to the group. `crate::a::{self, b}` is `crate::a` and `crate::a::b`.
  No path can follow `self`. `::{self}` and `for({self, a})`, which have no path before the group, are declaration errors.
- An empty group `{}` is a declaration error.
- `exact(crate::a::{b, c})` is `exact(crate::a::b)` and `exact(crate::a::c)`. The same holds for `direct(...)`.
- A group is expanded into several targets when the declaration is read, depth first from left to right. The `deny` in the example is
  the same single rule as `deny(crate::infra::db, crate::infra::http, crate::infra::filesystem, ::std::fs, ...)`.
  The decision, the specificity comparison, the check for overlap with a `forbid`, the warnings, and the display in diagnostics and in `graph` all work on each expanded target.
  `self` and `super` are resolved from the owner after the expansion.
- When the same target occurs more than once in one rule, the occurrences are merged into one. This includes targets that become equal after resolution, such as `self::a` and `crate::m::a`.
  A rule written with a group and a separate rule that lists the same targets one by one produce `redundant_rule`.

For groups in the selector of `for(...)`, see [Select several modules](for.md#select-several-modules).

## std macros

A std macro is matched by its std path, such as `::std::println`. A rule target written as `::println` is
read as `::std::println` (and likewise `exact(::println)`). `::vec`, `::panic`, and `::env`, for which std has a module of the same name,
are treated as `exact(::std::vec)` and so on, so that they do not include the module. Displayed declarations and warnings show the path after this rewrite.
Only a path that consists of one segment, the name of a std macro, is rewritten. For a crate of the same name, such as `matches`, do not write the whole `::matches`.
Write a path of two or more segments, such as `::matches::assert_matches`.

## Raw identifiers

A raw identifier (`r#type`) is treated as the name without `r#`. You can write a definition in `mod r#type` as `crate::r#type::User`, and it is displayed as `crate::type::User`.
The same holds in rule targets, in the scope of `incoming(item = ...)`, and in the selector of `for(...)`.

## Targets that do not exist

When no module and no definition matches a local target, the warning [`unknown_target`](lints.md) is reported. External paths are not matched.
