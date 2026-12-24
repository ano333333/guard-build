[日本語](ja/reason.md)

# reason

When you attach `reason = "..."` to a rule, a violation of the rule shows the reason. Use it to tell the person who caused the violation what to write instead.

```rust
import_guard::architecture! {
    outgoing {
        deny(crate::stores, reason = "State changes from the UI go through a Request");
        forbid(::reqwest, ::hyper, reason = "HTTP communication belongs in the clients layer");
        default(local, deny, reason = "Allow each dependency explicitly");
    }
    acyclic(reason = "components depend on each other in one direction only");
}
```

## Syntax

- You can write it on `allow`, `expect`, `allow_only`, `deny`, `forbid`, `deny_transitive`, `default`, and `acyclic`.
- The value is a non-empty string literal. Ordinary strings and raw strings (`r"..."`, `r#"..."#`) are accepted.
  A byte string, a C string, a literal with a suffix, and a value that is not a string are declaration errors.
- You can write it once, as the last argument. A trailing comma is optional. Writing it before a target, as in `deny(reason = "...", crate::a)`,
  or writing `reason` twice is a declaration error.
  Only `acyclic` has nothing but named arguments, so there you can also write it before `depth`, as in `acyclic(reason = "...", depth = 1)`.
- You can also write it without targets: `allow_only(reason = "...")`, `default(deny, reason = "...")`, and `acyclic(reason = "...")`.
- One rule has one reason, shared by all targets of the rule. The reason does not affect the decision.
  The reason is also not part of the displayed rule (such as `deny(crate::stores)`), so two identical rules that differ only in their reasons are reported as `redundant_rule`.

## Display

The reason is shown after the first line of the violation, as `reason: text` indented by two spaces. A rule without a reason shows no reason line.

```text
src/widgets/editor.rs:24: crate::widgets::editor -> crate::stores::Store violates outgoing deny(crate::stores) at src/widgets/mod.rs:8
  reason: State changes from the UI go through a Request
```

| Diagnostic | Reason shown |
|---|---|
| Direct violation | The reason of the rule that decided (`deny`, `forbid`, `allow_only`, `default(..., deny)`). When a rule of the parent layer decided, the reason of that rule |
| Path violation of `deny_transitive` or `acyclic` | The reason of that rule. It is shown before the steps of the path |
| `unused_allow` | The reason of that `allow` |
| `unfulfilled_expect` | The reason of that `expect` |
| Conflicts, declaration errors, and other warnings | None |

- A violation does not show the reasons of `allow` and `expect`. Apart from `unused_allow` and `unfulfilled_expect`, you can read them in `rules` of `cargo import-guard graph --format json`.
- When several rules declare the same default for the same module and the same direction (two `default(local, deny)` rules, two `allow_only` rules,
  an `allow_only` and a `default(deny)`, and so on), the rule shown in the violation is still the first rule, and the reason is that of the first rule in declaration order that has one.
- When one section has several `acyclic` rules, each is a separate rule with its own reason.
- When the string contains line breaks, the second and later lines continue with an indent of four spaces. A line break inside the reason is treated as LF even when the source uses CRLF.
