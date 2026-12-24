[日本語](ja/cli-explain.md)

# cargo import-guard explain

As the rules grow, it gets harder to follow why a reference is allowed or denied.
`explain` takes a source module and a referenced path. It shows the checks that apply to that reference and, for each check, the layers it walked, the rules that matched, and the result.
You do not need to write the reference in code. The decision uses the same function that `check` uses for actual references, so it agrees with the result of `check` for the same reference written in code.

```sh
cargo import-guard explain --from crate::widgets::editor --to crate::stores::Store
```

```text
Decision: DENY

Source: crate::widgets::editor
Target: crate::stores::Store (struct, defined in crate::stores)

outgoing: DENY
  crate::widgets::editor
    no rules
  crate::widgets
    allow_only(crate::stores, crate::domain)   matched, overridden by deny(crate::stores::Store)   src/widgets/mod.rs:3
    deny(crate::stores::Store)                 matched, more specific                              src/widgets/mod.rs:4
    => denied by deny(crate::stores::Store) at src/widgets/mod.rs:4
       reason: 状態の変更は Request を経由する

incoming: unconstrained
  crate::stores
    no rules

outgoing(struct): unconstrained
  crate::widgets::editor
    no rules
  crate::widgets
    no rules

incoming(struct): unconstrained
  crate::stores
    no rules
```

The `reason` line shows the reason string of the rule as declared. The fixture that produced this output declares it in Japanese.

| Option | Meaning |
|---|---|
| `--from <MODULE>` | The source module (required). Write it from `crate`. If it does not exist, the command fails and suggests modules with the same name, or the child modules of the nearest existing ancestor |
| `--to <PATH>` | The referenced path (required). A local path that starts with `crate`, or an external path that starts with `::`. `self` and `super` are resolved from the source module, and `r#type` is read as `type` (as in rule targets) |
| `--as <CATEGORY>` | Assumes a usage kind (`implement`, `construct`) or `deep`. You can give several, as in `--as construct,deep` or by repeating the option. `--as=` without a category is an error |
| `--format <text\|json>` | The default is `text` |
| Cargo target | The same as for `graph` (`--manifest-path`, `-p`, `--lib`, `--bin`, `--features`, `--all-features`, `--no-default-features`, `--target`) |

`--to` is interpreted in the following order.

1. If it is the path of a definition in the current configuration, it is that definition. The defining module and the kind are known, and the `outgoing(kind)` and `incoming(kind)` checks run too.
   An associated item such as `Type::new` and an enum variant are definitions too.
2. If it is the path of a module, it is a reference to that module itself (without a kind).
3. Any other local path is judged as a definition without a kind in the innermost module that contains the path, and
   the output notes `Note: no definition found for ...; judged by the path alone`.
4. For an external path, only `outgoing` is checked.

The assumptions of `--as` are as follows.

- `implement` and `construct` treat the reference as a reference of that usage, whatever the definition kind is, and add the `outgoing(usage kind)` and `incoming(usage kind)` checks.
- `deep` assumes that the reference is written with a path that names the defining module ([`named`](incoming-deep.md) holds the defining module and its ancestors).
  The `incoming(deep)` check is shown only with this assumption and only when an ancestor of the defining module is the owner of an `incoming(deep)`.
  Without `--as deep`, the reference names no module, like a reference written with only a name brought in by `use`.
- An external path has no usage kind and no written modules, so `--as` with an external path is an error.

## How to read the output

- The first line is the overall result. It is `DENY` if any check denies. Otherwise it is `ALLOW` if at least one check allows, and `UNCONSTRAINED` if no check decides.
- The checks that apply to the reference are all listed, in the [order of checks](judgment.md#order-of-checks) (`outgoing`, `incoming`, `outgoing(kind)`, `incoming(kind)`, `outgoing(usage kind)`, `incoming(usage kind)`,
  each `incoming(item = ...)` that matches the definition, `incoming(deep)`).
- For each check, the modules that were walked are listed from child to parent. The `outgoing` side walks up from the source module, and the `incoming` side walks up from the defining module.
  A module without rules in that direction shows `no rules`. A module that has rules, none of which match, and no default shows `no matching rule`.
- Each matched rule takes one line, with the rule, what happened, and the position, in this order. A rule with several matching targets takes one line too.
  For a `deny`, the line shows a target that was not lifted if there is one, and otherwise a target that was lifted. The JSON `target` is that target.

| Text | Meaning |
|---|---|
| `matched, decides` | This rule decided the layer |
| `matched, more specific` | This rule is more specific than a wider rule in the same layer, so this rule decided |
| `matched, not lifted by an allow` | An `allow` matched but did not lift this `deny`. Shown only for a path without a definition (interpretation 3 of `--to`). The specificity of targets is compared over the existing definitions, so sometimes neither target is more specific |
| `matched, overridden by deny(...)` | The rule matched, but a more specific `deny` in the same layer took precedence |
| `matched, overridden by forbid(...) of <module>` | The rule matched and decided the layer, but a `forbid` took precedence |
| `matched, lifted by allow(...)` | The `deny` matched, and a more specific `allow`, `allow_only`, or `expect` in the same layer lifted it |
| `matched, forbid cannot be overridden` | The `forbid` of the nearest layer matched. The reference is denied whatever any layer allows or sets as a default |
| `matched` | The rule matched, but a rule with the same effect came before it (a second or later `allow`, a `forbid` of a farther layer, and so on) |
| `no explicit rule decides, default used` | No explicit rule decided, and the default of this rule (`default(...)` or `allow_only`) decided |

- When a layer decides, the output continues with `=> denied by ... at position` (`allowed by` for an allow, `by the default of ...` for a default), and with the reason if the rule has a `reason`.
  When a `forbid` of another layer takes precedence, `, but forbid(...) of <module> denies` is appended.
- Above the layer that decided, only `forbid` is checked. Only the upper modules that have rules in that direction are shown,
  as `decided below: only forbid is checked here`, with `no matching forbid` if no `forbid` matched.
- A module whose rules were not applied because the reference stays inside its subtree shows `skipped: reference stays inside this module's subtree`.
  A module that `incoming(deep)` skipped because the reference is not deep for it shows `skipped: not a deep reference for this module`.
  Both are shown only for modules that have rules in that direction.
- When an `expect` matched and the check passed, the `expect:` line shows the result with every `expect` removed.
  If removing them gives a deny, the line says `is needed here (fulfilled)`. Otherwise it says `is not needed here (unfulfilled)`.
  The `unfulfilled_expect` warning is decided over all references together, so an `expect` that is not needed for this one reference does not always produce the warning.
- When the referenced path matches a target of a `deny_transitive` of the source module or its ancestors, the rules are listed at the end under
  `Apart from the direct decision, rules forbid reaching the target over any path of references:`.
  They are not part of the direct decision (the first line). `acyclic` is not listed.
- If the source module and the defining module are the same module, the output is `References inside one module are not checked.` and nothing more.

Rule positions are shown as relative paths for files under the current directory.

From the library, call `Analysis::explain(&Query { source, target, assume })` on the result of `inspect` to get the same content as an `Explanation`.
It returns `Err` when the declarations are invalid (`Analysis::valid` is `false`), when the source module does not exist, and when the path or an assumption is malformed.

## JSON

`--format json` prints the same content as JSON (it corresponds to the fields of `import_guard_build::Explanation`).

| Key | Content |
|---|---|
| `source`, `item`, `module`, `kind` | The source module, the judged path, the defining module (`null` for an external path), and the definition kind (`null` if there is none) |
| `guessed` | Whether the decision used interpretation 3 of `--to` |
| `qualifier` | For the path of an associated item or a variant whose preceding type, trait, or enum is a definition, the path of that definition. Otherwise `null` |
| `also` | What has the same path but was not explained. Each is a definition kind string, or `null` for a module |
| `same_module` | Whether the source module and the defining module are the same module. If `true`, `checks` is empty |
| `usages`, `deep` | The usage kinds and the `deep` assumed with `--as` |
| `decision` | `"DENY"`, `"ALLOW"`, or `"UNCONSTRAINED"` |
| `checks` | The array of checks. Each has `direction`, `verdict`, `layers`, `expects` (the `expect` rules that matched and let the check pass), and `without_expects` (the decision with them removed, or `null` if there is none) |
| `transitive` | The `deny_transitive` rules that apply |

Each element of `layers` has `owner`, `declared` (whether the module has rules in that direction), `above` (whether only `forbid` was checked, after a lower layer decided),
`skipped` (`"subtree"`, `"not_deep"`, or `null`), `rules`, `outcome` (the decision of this layer, or `null` if there is none), and `explained_by` (the rule that has the reason).
Each element of `rules` has `rule`, `target` (the matched target, `null` for a default), and `effect` (`{"effect": "decided"}`, `"forbids"`, `"matched_only"`, `"default_used"`,
`{"effect": "overridden", "by": rule}`, or `{"effect": "lifted", "by": rule}`).
A decision is one of `{"verdict": "denied", "rule": rule}`, `{"verdict": "allowed", "rule": rule}`, and `{"verdict": "unconstrained"}`.
A rule is expanded to `{"id", "owner", "declaration", "location": {"file", "line", "column"}, "reason"}`.

## Exit code

The command is a query, so the exit code is 0 even when the result is `DENY`.
It is 2 for wrong arguments, a `--from` that does not exist, and invalid declarations (the declaration errors are printed to standard error).
It is 1, as for `graph`, when the target cannot be resolved, for example when `cargo metadata` fails.

## Limits

- `--to` is the path of the definition itself. A re-exported name (`crate::api::Value` for `pub use crate::data::Value;`) is not a definition, so it falls under interpretation 3.
  A `use crate::api::Value;` in code is checked as a reference to the definition `crate::data::Value`, so give `--to crate::data::Value`.
- When several things have the same path (a function and a macro with the same name, a macro and a module, and so on), the command explains the first definition that has a kind that rules can name
  (in the order of the [list of kinds](kinds.md#definition-kinds)), and notes the others as `Note: ... is also the path of ...`. There is no way to choose.
- `--as implement` and `--as construct` run the check as assumed even when the assumption does not fit the definition kind. You can also query references that never occur, such as a `construct` of a function.
- `--as deep` assumes a path written through the defining module. A reference written with a re-export path through a module deeper than the defining module
  (the defining module is `domain`, and the written path is `crate::domain::internal::User`) cannot be reproduced, even if you pass the path of the definition to `--to`.
- You cannot query the check of the `Type` part of `Type::member` (the qualifier). When the code says `crate::b::S::new()`, `check` judges a reference to `S` apart from the reference to `S::new`,
  but `--to crate::b::S::new` shows only the reference to `S::new`. In this case the output notes
  `Note: a path written as ... also names crate::b::S, which check judges as a reference of its own`, so query `--to crate::b::S` as well.
  With the path of a type in `--to`, the command shows the checks for a direct reference to the type.
  A qualifier does not go through the `outgoing` and `incoming` checks. In `incoming(deep)`, when the defining module of the member is inside the subtree of the owner, the qualifier is left to the reference to the member.
  `incoming(deep)` decides by the source module alone, so the decision is the same as the result of passing the member to `--to`.
- The scope of the analysis and the handling of the Cargo target are the same as for `graph`.
