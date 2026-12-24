[日本語](ja/incoming-item.md)

# incoming(item = ...)

`incoming(item = target)` states, on the defining side, which modules may use particular definitions.
The target written after `item = ` is called the scope. The rules in the block apply only to references to definitions that match the scope.

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(item = self::User::new) {
        allow_only(crate::factory, reason = "create User only in factory");
    }
    incoming(item = self::User::delete) {
        allow_only(crate::usecases::delete_user);
    }
}
```

```rust
let u = User::new();     // a violation outside factory
u.delete();              // a violation outside usecases::delete_user (method calls are checked too)
fn show(u: &User) {}     // allowed anywhere (the User type is outside the scope)
u.name();                // allowed anywhere (other methods are outside the scope)
```

A violation is reported as `crate::ui -> crate::domain::User::new violates incoming(item = crate::domain::User::new) allow_only(crate::factory) at ...`.

## How to write a scope

You write a scope in the same way as a rule target of `outgoing`. You can use `exact(...)`, `direct(...)`, `*`, `**`, and `{...}` groups.

| Scope | Definitions that match |
|---|---|
| `item = self::User` | `User` and its associated items (`User::new` and so on) |
| `item = exact(self::User)` | The `User` type itself. Its associated items are not included |
| `item = self::User::{new, delete}` | `User::new` and `User::delete` |
| `item = self::internal` | The child module `internal` and every definition under it |
| `item = direct(self)` | The items that the owner defines directly. The definitions of child modules are not included |

## Rules

- Inside the block you can write the same operations as in `incoming` (`allow`, `expect`, `allow_only`, `deny`, `forbid`, `default`). The targets of the operations are source modules.
- A scope can point only at definitions inside the owner's subtree. After `self`, `super`, and `for` are resolved,
  a target whose part before the first `*` or `**` is neither the owner nor under it (`item = crate::other::X`, or `item = crate::*::User` written in `domain`) and
  an external path (`item = ::std::fs`) are declaration errors. An empty block without rules is checked as well.
- You can write only one `item = ` in one `incoming(...)`. You cannot combine it with definition kinds or usage kinds (`incoming(item = self::A, fn)` is a declaration error).
  To put several definitions in one scope, use a group.
- `outgoing(item = ...)` is a declaration error. In `outgoing` the rule target itself points at a definition, so write `outgoing { deny(exact(crate::domain::User::new)); }`.
- Each scope is an independent check. It is judged separately from `incoming` without a category, from `incoming(kind)`, and from `incoming(item = ...)` with other scopes, and all of them must allow the reference.
  For example, even with `incoming { allow(crate::ui); }`, `incoming(item = self::User::new) { allow_only(crate::factory); }` makes `User::new()` in `ui` a violation.
- When several scopes match one definition (`item = self::User` and `item = self::User::new`), each scope judges the reference.
- A qualifier (the `User` of `User::new()`) is also checked if it matches the scope. `item = exact(self::User)` matches the `User` of `User::new()`.
- Inheritance, specificity, and defaults work as in the other directions. The layers are followed from child to parent among the blocks with the same scope.
  Two scopes are the same when their target lists are equal after `self`, `super`, and `for` are resolved, groups are expanded, and the targets are sorted and deduplicated.
  Scopes written differently are the same scope if they resolve to the same targets (`item = self::user::User::new` in `domain` and `item = self::User::new` in `domain::user`).
  Scopes with different target lists are different scopes even when the same definitions match (`item = self::User` and `item = self::User::**`).
  Several blocks with the same scope in the same module are merged into one layer.
- Diagnostics and `graph` show a scope with its resolved paths. A group is expanded and sorted, as in `incoming(item = crate::domain::User::delete, crate::domain::User::new)`.
- `for(*) { incoming(item = self::Id) { deny(crate::ui); } }` applies to the `Id` of each selected module.
- A raw identifier (`r#type`) is treated as the name without `r#`. You can write a definition in `mod r#type` as `item = crate::r#type::User`, and it is shown as `crate::type::User`.
  The same holds for rule targets and for the selectors of `for(...)`.
- If a target of the scope matches neither a module nor a definition of the current configuration, the `unknown_target` warning is reported (`item = self::User::neww`, or the `for` above applied to a module without `Id`).

## References from inside the subtree

As with other rules, the rules do not apply to references from inside the owner's subtree.
A scope declared in `domain` does not restrict use from modules inside `domain`, such as `domain::service`.
To also restrict use from sibling modules inside the same `domain`, write the declaration in the module that contains the definition (for example `domain/user.rs`).
References inside one module are not checked, wherever the declaration is.

## Limits

The analysis can miss references (see [What is analyzed and its limits](analysis.md)). For example, it cannot read references in the expansion of a macro or in a method call whose type inference fails.
For restrictions that matter for safety, such as authorization, do not rely on this rule alone. Enforce them with types and Rust visibility as well.
