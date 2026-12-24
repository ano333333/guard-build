[日本語](ja/incoming-deep.md)

# incoming(deep)

`incoming(deep)` restricts only the references that are written with a path that names a descendant module of the owner.
A reference that goes through the owner itself (a re-exported name) is not covered. You can therefore state, for each source module, the policy "from outside, refer to the name at the public entry".

```rust
mod domain {
    import_guard::architecture! {
        incoming(deep) {
            allow_only(crate::service, reason = "import domain types from crate::domain");
        }
    }
    pub mod internal { pub struct User; }
    pub use internal::User;
}
```

```rust
// crate::ui
use crate::domain::User;            // OK (not deep)
use crate::domain::internal::User;  // violation
// crate::service
use crate::domain::internal::User;  // OK (a target of allow_only)
```

```mermaid
flowchart LR
    U["ui"] -->|allowed| D["domain (owner)"]
    D --> I["domain::internal"]
    S["service"] -->|allowed| I
    U -.->|denied| I
```

A violation is reported as `crate::ui -> crate::domain::internal::User violates incoming(deep) allow_only(crate::service) at ...`, followed by the `reason` if there is one.
An `outgoing { deny(crate::domain::internal); }` written in the source module is matched by the defining module, so it cannot tell the two `use` lines above apart.

## Example declarations

| Declaration (`domain/mod.rs`) | Meaning |
|---|---|
| `incoming(deep) { default(deny); }` | From outside, always refer to `crate::domain::name` |
| `incoming(deep) { allow_only(crate::service); }` | Only `service` may refer to descendant modules directly |
| `incoming(deep) { deny(crate::ui); }` | Enforce the public entry only for `ui` |

## Deep references

For each reference, the modules that the written path names are recorded. They are all the prefixes of the path (including the whole path) that resolve to a module.
If at least one of the named modules is a proper descendant of the owner, the reference is deep for that owner.

| Written form | Named modules |
|---|---|
| `crate::domain::internal::User::new()` | `crate`, `crate::domain`, `crate::domain::internal` |
| `use crate::domain::internal;` | The same |
| `use crate::domain::internal::*;`, `use crate::domain::internal::{*};` | The same (the path before the glob is treated as the whole path) |
| The `internal::User` of `use crate::domain::{internal::User, Other};` | The same (a nested `use` is joined with the outer path) |
| `i::User` after `use crate::domain::internal as i;` | `crate::domain::internal` (an alias, `self`, and `super` are recorded as the module that they resolve to) |
| `use crate::domain::User;` | `crate`, `crate::domain` (not deep) |
| A name imported with `use` (`User`, `User::new()`) | None (the `use` itself has already been checked) |

## Rules

- You can write only `incoming(deep) { ... }`. `outgoing(deep)` is a declaration error, because nothing determines the module for which the reference is deep.
- Inside the block you can write the same operations as in `incoming` (`allow`, `expect`, `allow_only`, `deny`, `forbid`, `default`). The targets of the operations are source modules.
- You can write `deep` next to definition kinds and usage kinds, as in `incoming(deep, construct)`. The result is the same as placing the same rules in each category. You cannot combine it with `item = ...`.
- As with the other `incoming(category)` blocks, the decision follows the layers from the defining module to its ancestors. The only difference is that it skips the layers for which the reference is not deep.
  Inheritance, specificity, defaults, and `forbid` work as usual.
- The covered references are those whose defining module is in the owner's subtree. If `domain::internal` re-exports a definition of another module and
  you write it as `crate::domain::internal::X`, the defining module is outside `domain`, so the `incoming(deep)` of `domain` does not check it.
- The rules do not apply to references from inside the owner's subtree. The `pub use internal::User;` of `domain` itself is not a violation.
- It is a check independent of `incoming` without a category, `incoming(kind)`, and `incoming(item = ...)`.
  Adding `incoming { allow(crate::ui); }` does not lift a violation of `incoming(deep)`.
- It can be nested. When both `domain` and `domain::internal` have `incoming(deep)`, `crate::domain::internal::sub::X` is deep for both, and
  the layer of the child (`internal`) judges first. `crate::domain::internal::X` is not deep for `internal`, so only the layer of `domain` judges it.
- `expect` also works. `incoming(deep) { expect(crate::ui); default(deny); }` is fulfilled if `ui` has a deep reference, and otherwise reports `unfulfilled_expect`.
- A module without child modules cannot have deep references, so a rule of `incoming(deep)` there produces the [`ineffective_rule`](lints.md) warning.
  For a rule combined with other categories, as in `incoming(deep, construct)`, the warning covers only the `incoming(deep)` part.

## References that are not covered

The following references have no written path, or their path cannot be resolved, so `incoming(deep)` does not cover them.

- Method calls (`user.save()`). They have no written path.
- Paths inside macro arguments and attributes (`vec![crate::domain::internal::User::new()]`, `#[derive(...)]`, serde strings).
  These references are read from tokens, so no named modules are recorded for them.
- Unresolved paths and external paths.
- Qualifiers (the `User` of `crate::domain::internal::User::new()`). The main reference of the same path (`User::new`) is checked, so the qualifier is not reported a second time.
  However, when the defining module of the main reference is outside the owner's subtree, the main reference does not pass through the owner's layer, so the qualifier is checked instead.
  This applies to a method of another module's trait (`crate::domain::internal::User::make()` where `make` is a method of `crate::traits::Make`),
  to an associated item that cannot be resolved, such as a method of an external crate's trait (`crate::domain::internal::User::default()`), and
  to a variant of another module's enum written through a type alias (`crate::domain::internal::Alias::Variant`).
  The violation is reported as a reference to the type: `crate::ui -> crate::domain::internal::User violates incoming(deep) ...`.
  The modules that a qualifier names are taken from the path up to the type (`crate::domain::internal::User`).

## When to use Rust visibility instead

If you only need to force every source module through the same route, Rust visibility is enough (make `mod internal` private and write `pub use`).
`incoming(deep)` is useful when the permitted route differs by source module, as in the example above. `pub(in path)` can name only an ancestor module.
