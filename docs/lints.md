[日本語](ja/lints.md)

# Warnings and strict checks

## Strict checks

An ordinary check reports a declaration that has no effect as a warning and does not fail. To turn warnings into errors as well, use a strict check.

| Method | Ordinary | Strict |
|---|---|---|
| build.rs | `import_guard_build::check("src/main.rs");` | `import_guard_build::check_strict("src/main.rs");` |
| CLI | `cargo import-guard check` | `cargo import-guard check --strict` |

In a strict check, every warning fails the build, including an unused `allow` and an unfulfilled `expect`.
For an exception that only a particular configuration uses, put the matching `#[cfg(...)]` on the declaration as well.

## Format of warnings

A declaration that has no effect is reported in the form `lint name: rule position: text`.
`check` prints it as a Cargo warning, and `check_strict` turns it into an error.
`analyze_with_warnings` returns the pair of errors and warnings, and `inspect` returns `warnings`, both as `Diagnostic` values (see [Diagnostics and the library API](diagnostics.md)).
The `code` of a warning carries the lint name, as in `Code::Lint("unused_allow")`.
`cargo import-guard graph` prints warnings to standard error as `warning:`.
The rule position is the line of the operation name of the rule. `unmatched_selector` points at the line of the `for` keyword.
An `unknown_target` for the scope of `incoming(item = ...)` points at the line of the target right after `item = `.
`no_declarations` is a warning about the whole crate, so it has no position, and its text starts with the path of the crate root.
When the same target is written in several rules of the same `architecture!`, `unknown_target` is reported only for the first rule.

## List of warnings

| lint | Reported when |
|---|---|
| `unused_allow` | An `allow(...)` matches no reference in the active configuration |
| `unfulfilled_expect` | No reference in the active configuration needs an `expect(...)` (see [`expect`](expect.md)). This includes the case where no reference matches it |
| `unknown_target` | No module and no definition matches a local target. Targets of `incoming` and of `direct(...)` are matched against modules only |
| `unmatched_selector` | `for(...)` selects no module |
| `ineffective_rule` | A rule that, by the structure, applies to no reference (see below) |
| `no_declarations` | There is no active `architecture!` call at all |
| `redundant_rule` | Rules with the same module, direction, and operation and the same set of targets (for `default`, the same path kind and decision) are duplicated |

## unknown_target

`unknown_target` matches the paths after `self`, `super`, and `for` are resolved,
including associated items, enum variants, `exact`, `*`, and `**`. External paths are not matched.
A `deny` of a target that exists but that nothing uses is treated as a normal declaration.
`direct(P)` is reported when no module matches P. When a module exists, it is not reported even if the module has no definition directly in it.
The targets of the scope of `incoming(item = ...)` are matched against both modules and definitions, like the targets of `outgoing`.
The warning is reported for each owner module, even for an empty block without rules. Even when nothing matches the scope, the other warnings apply to the rules inside the block as usual.
A module or a definition that cfg disables is treated as nonexistent, so the warnings change with the configuration.

## ineffective_rule

`ineffective_rule` is reported in the following cases.

- A declaration does not apply to references inside the subtree of its own module. Therefore an `allow`, `deny`, or `forbid` that targets only the inside of the subtree
  (for example `outgoing { deny(crate::domain); }` in the crate root, or `deny(self::inner)`) has no effect.
  Whether `direct(P)` is inside the subtree is determined by the whole subtree of P.
- The source module of `incoming` is always a module of your own crate, so an external path as a target has no effect.
- `outgoing(kind)` matches only local definitions, so an external path as a target has no effect
  (for example `outgoing(fn) { deny(::std::fs); }`, `outgoing(fn) { allow_only(::std); }`).
- `default` and `allow_only` also judge paths outside their targets, so they restrict references that cross the boundary even when the targets are inside the subtree.
  They are judged to have no effect only when they set a default for no path kind at all (for example `default(local, deny)` in the crate root,
  `incoming { default(deny); }`, an `allow_only` that has only local targets, an `allow_only` in `incoming` that has only external targets).
  A rule in `outgoing` of the root that sets a default for external paths (`default(deny)`, `default(external, ...)`, `allow_only(::std)`, an empty `allow_only()`) is effective.
- In a module without child modules, no reference can exist that `incoming(deep)` applies to. For a rule that combines it with other categories (`incoming(deep, construct)`),
  only the `incoming(deep)` part is reported, and the other warnings apply to the remaining categories as usual.
- In a module without child modules, `acyclic()` and `acyclic(depth = N)` cannot find a cycle. `deny_transitive` is not reported, because a path can leave and reenter the subtree.

## redundant_rule

`redundant_rule` treats rules as identical regardless of the order of the targets and of different spellings of the same set, such as `crate::x` and `crate::x::**`.
Two `direct(P)` targets are identical when the patterns P describe the same set. A `direct(...)` target and a target of another form are
not identical, even when they match the same definitions in the current configuration.
Only declarations that select the same set of modules are compared.
`acyclic` rules are compared only when they have the same depth (`acyclic()` and `acyclic(depth = 1)` are not duplicates).
When the same rule is written three or more times, each rule from the second on is reported once, paired with the first of the duplicated rules.
Rules of `incoming(item = ...)` are compared only when they have the same scope.
Several `allow_only` rules form a union, so no warning is reported when their targets do not intersect.

## What the warnings cover and how they overlap

`unused_allow` does not apply to `default` and `allow_only`, and a `default`, which has no target, does not produce `unknown_target` either.
`unused_allow` is not reported for `expect` either. An `expect` that no reference matches is `unfulfilled_expect`.
`redundant_rule` also compares `expect` rules with one another. `allow` and `expect` are different operations, so they are not duplicates even with the same targets.

One rule receives only its most fundamental warning. For example, a rule whose target does not exist is exempt from `ineffective_rule` and
`redundant_rule` (`unused_allow` is still reported).
An `expect` for which `unknown_target` or `ineffective_rule` is reported does not receive `unfulfilled_expect` in addition.
`unfulfilled_expect` and `redundant_rule` are separate matters, so an `expect` that meets both receives both.
When the declarations contain an error or a conflict, no warning is reported.

## Limits

- The decision relies only on the declarations and the definitions of the current configuration. It does not infer anything from whether references actually exist.
  A target that exists only in another configuration produces no warning if you analyze only in that configuration.
- Fields and re-exported names do not count as definitions.
  A rule that targets a re-exported name does not match in practice either, because references in ordinary code are matched at the defining module.
  A path written inside the arguments of a macro is matched as written, so a rule on a re-exported name can match it.
  `unknown_target` is still reported in that case.
- `redundant_rule` looks only at pairs of two rules. It does not report duplication with a rule of a parent module, or containment
  such as `default(local, deny)` inside `default(deny)`.
