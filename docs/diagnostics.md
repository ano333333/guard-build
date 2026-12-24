[日本語](ja/diagnostics.md)

# Diagnostics and the library API

## Functions

import-guard-build exports the following functions.

| Function | Use |
|---|---|
| `check(root)` | Call it from build.rs. It panics if there are violations or declaration errors, and prints warnings as `cargo:warning=` |
| `check_strict(root)` | Like `check`, but warnings are errors too ([Warnings and strict checks](lints.md)) |
| `analyze(root, &cfg)` | Returns the violations and declaration errors as `Vec<Diagnostic>` |
| `analyze_with_warnings(root, &cfg)` | Returns the pair of errors and warnings, `(Vec<Diagnostic>, Vec<Diagnostic>)` |
| `inspect(root, &cfg)` | Returns the rules, the references, the decision in each direction, and the effective decisions as an `Analysis` |
| `inspect_with(root, &cfg, &options)` | `inspect` with `Options`. You can pass the external crate names in `Options::externs` ([What counts as an external path](analysis.md#what-counts-as-an-external-path)) |
| `cargo_cfg(vars)` | Builds `CfgOptions` from `CARGO_CFG_*` pairs |
| `Analysis::explain(&query)` | Returns how one reference is judged as an `Explanation` ([`cargo import-guard explain`](cli-explain.md)) |

`check` reads the features and the target from the `CARGO_CFG_*` variables of build.rs, and excludes test.
To call the analysis directly, pass `CfgOptions` to `analyze(root, &cfg)`.
[`cargo import-guard graph`](cli-graph.md) uses the result of `inspect`.

```rust
let cfg = import_guard_build::cargo_cfg([
    ("CARGO_CFG_FEATURE".into(), "native,logging".into()),
    ("CARGO_CFG_TARGET_OS".into(), "linux".into()),
]);
let issues = import_guard_build::analyze(std::path::Path::new("src/main.rs"), &cfg);
for issue in &issues {
    println!("{issue}");
}
```

The results of `analyze` and `analyze_with_warnings` are both ordered by file, line, column, and message, and diagnostics with the same content are merged into one.
`Analysis::errors` and `Analysis::warnings` of `inspect` are the same diagnostics.

## Diagnostic

A `Diagnostic` has the following information.

| Field | Content |
|---|---|
| `level` | `Level::Error` or `Level::Warning` |
| `code` | The kind of diagnostic. `Code::name()` returns `outgoing`, `incoming`, `acyclic`, `deny_transitive`, `declaration` (a parse or resolution failure), `conflict` (a conflict between rules), or a lint name. A violation of `outgoing(kind)` is `outgoing`, and a violation of `incoming(kind)` is `incoming`. A usage kind violation also takes the code of its direction. A violation of `incoming(item = ...)` is `incoming` |
| `message` | The message without a position. Only conflicts and `redundant_rule` include the other rule with its `file:line` in the message |
| `location` | The primary position. For a violation it is the reference. For a path violation it is the reference of the first step. For a declaration error it is the token with the error. For a conflict it is the rule that the message names first. For a warning it is the rule |
| `rule` | The index of the corresponding rule in `Analysis::rules` |
| `notes` | Notes. There are `rule` (the declaration and position of a rule), `reason` (the string of the `reason = "..."` of a rule, without a position), and `step` (one step of a path: the position of the reference that makes the step, and its source module and referenced module). A `reason` comes directly after its `rule` |

A `Location` has the file, the start line and column, and the end line and column. Lines and columns start at 1, a column counts characters, and the end position is exclusive.
The position of a reference runs from the first token of the reference to the end of its syntax node.
The position of a rule is the operation name of the rule (`deny`, `default`, `acyclic`, and so on), not the position of the `architecture!` call.
In a declaration of several lines, the position is the line of each rule, and rules on the same line differ by column.
A rule that `for(...)` expands to several modules has the same position in every module. The position of `for(...)` itself is the `for` keyword.
If one line has two references to the same definition, they are returned as two `Diagnostic` values with different columns. You can tell them apart by the JSON spans and by the column in `rendered`.
`Display` does not print the column, so the two values print the same string. Output that lists strings (the panic and the `cargo:warning` lines of `check`,
the standard error and the JSON `errors` and `warnings` of `cargo import-guard graph`, and `cargo import-guard check` without JSON)
goes through `display_lines`, which prints each distinct line once.

## Text format

`Display` produces the string that `check` prints. The first line has the following form for each kind. The position is `file:line`, and the column is not printed.
From the second line on, indented by two spaces, a `reason` note is printed as `reason: text` and a `step` note as `reference position: source module -> referenced module`
(see [reason](reason.md)).
The `check` function of build.rs prints each line of a warning as its own `cargo:warning=`, so the reason line is a separate Cargo warning.

| Kind | First line |
|---|---|
| Direct violation | `reference position: source module -> referenced path violates rule declaration at rule position` |
| Path violation | `a -> b -> ... violates rule declaration at rule position` |
| Declaration error | `position: message` |
| Conflict | `message` |
| Warning | `lint name: rule position: message` |

The rule declaration shows the direction, the operation, and the targets as declared, for example `outgoing deny(crate::stores)`, `outgoing(inherent, fn) deny(crate::domain)`, `incoming(struct, enum) allow_only(crate::a)`, `outgoing default(local, deny)`,
`acyclic()`, and `acyclic(depth = 1)`.
The path of `acyclic(depth = N)` is the sequence of modules after collapsing, and the `step` of each step has the actual source module and referenced module
(see [acyclic](acyclic.md)).
In the path of `deny_transitive`, the last element is the definition that matches the rule, not a module
(for example `crate::entities -> crate::vos -> crate::clients::Client violates outgoing deny_transitive(crate::clients) at src/lib.rs:4`).

## The result of inspect

The articles mention the following items of `Analysis`.

| Item | Content | Article |
|---|---|---|
| `Reference::checks` | The results of the checks that one reference went through, in the [order of checks](judgment.md#order-of-checks) | [How a reference is judged](judgment.md) |
| `RuleInfo::excused` | The number of checks in which the `expect` was fulfilled | [`expect`](expect.md) |
| `RuleInfo::depth` | The N of `acyclic(depth = N)` | [`acyclic`](acyclic.md) |
| `PathViolation::path`, `PathViolation::steps` | The path of a path violation and its steps | [`acyclic`](acyclic.md) |
| `Analysis::valid` | Whether the declarations have no errors and no conflicts | [`cargo import-guard explain`](cli-explain.md) |
