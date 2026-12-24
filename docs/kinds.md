[日本語](ja/kinds.md)

# Categories: definition kinds and usage kinds

In the parentheses of `incoming(...)` you can write definition kinds (what the reference points at) and usage kinds (how the reference uses it).
The two are separate axes, and both are called categories.
You can write the same categories in the parentheses of `outgoing(...)` (see [Categories on outgoing](#categories-on-outgoing)).
You can also write `deep` in the parentheses. [`incoming(deep)`](incoming-deep.md) describes `deep`.

## Definition kinds

For example, you can let the UI use the types of `domain`, limit inherent operations to the service layer, and limit the use of traits to the service layer and the adapters.

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(inherent) { allow_only(crate::service); }
    incoming(trait) { allow_only(crate::service, crate::adapter); }
    incoming(fn) { deny(crate::ui); }
    incoming(struct, enum, union) { deny(crate::infra); }
    incoming(const, static) { deny(crate::ui); }
    incoming(type) { deny(crate::infra); }
    incoming(macro) { allow_only(crate::service); }
}
```

| Category | What is checked | Decision in the example above |
|---|---|---|
| `trait` | References to a trait, bounds, impl declarations, associated items that come from a trait | The adapter can write `impl Repository for Db` |
| `inherent` | Inherent associated functions, methods, and associated constants | The UI can receive a `User`, but `User::new()`, `user.save()`, and `User::LIMIT` are denied |
| `fn` | Free functions (not associated functions or methods) | The UI cannot call `domain::load()` |
| `struct` | References to the definition of a struct | infra cannot import `domain::User` |
| `enum` | References to an enum and its variants | infra cannot refer to `Status::Ready` |
| `union` | References to the definition of a union | infra cannot refer to `domain::Bits` |
| `type` | References to a type alias (`type Id = User;`) | infra cannot refer to `domain::Id` |
| `const` | References to a constant (not an associated constant) | The UI cannot refer to `domain::MAX` |
| `static` | References to a static variable | The UI cannot refer to `domain::COUNTER` |
| `macro` | Calls and imports of a `macro_rules!` or `macro` of your own crate | The UI cannot call `domain::build!()` |

The referenced definition determines the category.

- An associated constant or associated type of a trait is `trait`. An inherent associated constant is `inherent`. Neither belongs to `const` or `type`.
- A reference to a type alias is `type`, and the type behind the alias is not followed. A reference to the `Id` of `type Id = User;` is not `struct`.
  `Id::new()` is checked as a reference to the alias `Id` (`type`) and a reference to `User::new` (`inherent`).
- A macro is a definition of the module that contains its text, even with `#[macro_export]`. An `m` written in `defs` is `crate::defs::m`, and
  a call written as `crate::m!()` is still checked by the `incoming(macro)` of `defs`. `defs::m!()`, an `m!()` imported with `use`, and
  an `m!()` available through `#[macro_use]` are all checked. Derive macros, attribute macros, and macros of external crates are not checked.
- When a macro has the same name as a function or a type, `name!(...)` is a reference to the macro and `name(...)` is a reference to the function.
  A `use` that imports both is checked as a reference to each.
- When you write an enum variant through a type alias, as in `Alias::Variant`, it is also checked as a reference to the alias (`type`) and a reference to the variant (`enum`).
- A module has no category. There is no `impl` category either (it is a declaration error). An inherent associated item is `inherent`, and the implementation of a trait is the usage kind `implement`.

When you name several categories, as in `incoming(struct, enum)`, the rules apply to a reference that matches any of them.
`incoming` without a category and the rules of each category are judged independently, and both must allow the reference.
For example, an `allow` in `incoming(fn)` alone cannot allow a source module that `incoming` denies.
Inheritance from parents and the specificity of paths are judged for each category separately.

An inherent operation is checked at the defining module of the type. An operation that comes from a trait is checked at the defining module of the trait.
For example, if `user.save()` is a trait method, `incoming(trait)` covers it.
When the type name is also written, as in `User::new()`, the reference to the type and the reference to the associated function are each checked.
`incoming(inherent)` does not restrict construction with a struct literal. To restrict construction, use `construct` from the [usage kinds](kinds.md#usage-kinds) below.
No category can restrict the reading of a field.

## Usage kinds

How a reference uses its definition determines the usage kind.
For example, you can separate the modules that may use a trait from the modules that may implement it.

```rust
// src/domain/mod.rs
import_guard::architecture! {
    incoming(implement) { allow_only(crate::adapters); }
    incoming(construct) { allow_only(crate::factory); }
}
```

```rust
fn process(repo: &impl Repository) {}      // allowed anywhere
impl Repository for MyRepository {}        // a violation outside adapters
let u = User { id: 1 };                    // a violation outside factory
```

| Category | What is checked | What is not checked |
|---|---|---|
| `implement` | The `Trait` of `impl Trait for Type`. This includes `unsafe impl`, generic impls, and negative impls (`impl !Trait for T`) | Trait bounds, `dyn Trait`, `impl Trait` types, supertrait declarations, calls to trait methods, `#[derive(...)]`, impls that a macro generates, and the inherent `impl Type {}`. The implemented type (the `for Type` side) is not checked either |
| `construct` | References in expression position that directly create a value of a struct, a union, or an enum variant (see the table below) | Patterns (`let User { id } = u;`, `match` arms, the left side of the destructuring assignment `User { id } = u;`), type positions, construction through a factory function (`User::new()`), expressions inside macro arguments (`vec![User { .. }]`), and record expressions through a type alias |

`construct` covers the following forms. A path expression counts as construction even when it is not called (for example, when it is only passed as a function).

| Form | Examples | Definition that rules match | Definition kind |
|---|---|---|---|
| Record expression | `User { id: 1 }`, `User { ..base }`, `Bits { a: 1 }` | The struct or the union | `struct`, `union` |
| Record variant | `Status::Failed { code }` | `Status::Failed` | `enum` |
| Path expression of a tuple struct or unit struct | `Id(1)`, `Marker`, `map(Id)` | The struct | `struct` |
| Path expression of a tuple variant or unit variant | `Status::Ready`, `Status::Code(1)`, `map(Status::Code)` | `Status::Ready` and so on | `enum` |

- A reference with a usage kind is also checked by its definition kind. `impl Repository for X` needs
  to be allowed by both `incoming(trait)` and `incoming(implement)`. For example, if you write `incoming(trait) { allow_only(crate::service); }` together with
  `incoming(implement) { allow_only(crate::adapters); }`, an impl in `adapters` violates `incoming(trait)`.
- You can write a usage kind next to definition kinds, as in `incoming(trait, implement)`. The result is the same as placing the same rules in each category.
- Usage kinds behave like definition kinds in that each category is judged independently, and in how inheritance, specificity, and defaults work.
- `Self { .. }` and `Self(..)` (including a `Self` passed as a function and the `Self` of a unit struct) are checked as a `construct` reference to the implemented type
  when the module that defines the implemented type differs from the module that contains the impl.
  For example, the `Self { .. }` in `impl crate::domain::User { fn make() -> Self { Self { id: 0 } } }` written in another module is a violation.
  Any other `Self` (a return type, a pattern, the qualifier of `Self::new()`) is not counted as a reference. `Self::Ready` is a reference to the variant.
- When you write a variant through a type alias, as in `Alias::Failed { code }`, it is checked as construction of the variant.
  `Alias { id: 1 }`, which uses the alias itself in a record expression, is only a reference to the alias (`type`) and is not covered by `construct`.
- A qualifier (the `User` of `User::new()`) and a path read from the tokens inside a macro or an attribute have no usage kind.
- External crates are not loaded, so an external path has no usage kind either. The implementation of an external trait and the construction of an external type are not judged.

## Categories on outgoing

`outgoing(kind)` is the counterpart of `incoming(kind)`. It restricts references from the source side, by the definition kind of the referenced definition.
For example, you can let the UI refer to the types and traits of `domain` and deny it from running the logic.

```rust
// src/ui/mod.rs
import_guard::architecture! {
    outgoing(inherent, fn) {
        deny(crate::domain, reason = "run domain logic through a use case");
    }
}
```

| Reference inside `ui` | Kind | Decision |
|---|---|---|
| `fn show(user: &domain::User)`, `T: domain::Repository` | `struct`, `trait` | Allowed (outside the rule) |
| `User::new()`, `user.save()` | `inherent` | Denied |
| `domain::load()` | `fn` | Denied |

- The kinds are the same 10 kinds as in `incoming(kind)`, and the category of a reference is determined in the same way. An empty `outgoing()` and a repeated kind are declaration errors.
- A rule applies to a reference whose source module is in the owner's subtree and that points at a definition of a named kind.
  Targets are written and matched as in `outgoing` without a category: by the path of the definition and by the defining module. You can also write `exact(...)` and `direct(...)`.
- The operations you can write are `allow`, `expect`, `allow_only`, `deny`, `forbid`, and `default`.
  A path of references has no kind, so you can write `deny_transitive` only in `outgoing` without a category.
- Naming several kinds, as in `outgoing(inherent, fn)`, is the same as placing the same rules in each category.
- `outgoing` without a category and each `outgoing(kind)` are judged independently, and all of them must allow the reference.
  For example, even with `outgoing { allow(crate::domain); }`, `outgoing(fn) { deny(crate::domain); }` denies `domain::load()`, and
  the diagnostic shows `outgoing(fn) deny(crate::domain)`.
- Inheritance from parents and the specificity of paths are judged for each category separately. A child's `outgoing(fn) { allow(crate::domain::load); }` can lift
  a parent's `outgoing(fn) { deny(crate::domain); }`, but an `allow` in the child's `outgoing` without a category cannot.
- The type name part (the qualifier), such as the `User` of `User::new()`, is also checked by the `outgoing(kind)` of its kind.
  When the associated item cannot be resolved (for example `User::default()`, which calls a method of an external crate's trait), the type is still checked as a qualifier if the type resolves.
  For example, `outgoing(struct) { deny(crate::domain); }` denies the `User` of `User::new()`.
  `outgoing` without a category does not check qualifiers.

In the parentheses of `outgoing(...)` you can also write the [usage kinds](kinds.md#usage-kinds) `implement` and `construct`. You can write them next to definition kinds.
For example, `outgoing(construct) { deny(crate::domain); }` denies references from the owner's subtree that directly create a value of `domain`.
A qualifier has no usage kind, so it is not checked. Everything else (target matching, the operations you can write, inheritance, and specificity) is the same as for `outgoing(kind)`.

External crates are not loaded, so an external path has neither a definition kind nor a usage kind. `outgoing(kind)` and `outgoing(usage kind)` judge only the definitions of your own crate.

- `default(deny)`, `default(allow)`, and an empty `allow_only()` cover only local paths.
- `default(external, ...)` is a declaration error.
- An `allow`, `deny`, or `forbid` whose target is an external path, and an `allow_only(::std)` whose targets are all external paths, match nothing and
  produce the [`ineffective_rule`](lints.md) warning.
