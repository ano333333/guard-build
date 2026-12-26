[日本語](ja/README.md)

# import-guard documentation

Each article explains one part of import-guard: how to write declarations, how references are judged, and how to use the tools.
The [README of the repository](../README.md) has an overview and representative examples.

## Getting started

| Article | Contents |
|---|---|
| [Setup and build time](setup.md) | The build.rs method, the CLI method, and measured build times |
| [Writing declarations](architecture.md) | The structure of `architecture!`, where each part can go, and aliases of the macro |

## Sections

| Article | Contents |
|---|---|
| [`outgoing`](outgoing.md) | Restrict the references that leave the owner, by referenced path |
| [`incoming`](incoming.md) | Restrict the references to the owner's definitions, by source module |
| [Categories](kinds.md) | Definition kinds and usage kinds, such as `incoming(trait)`, `outgoing(fn)`, and `incoming(construct)` |
| [`incoming(item = ...)`](incoming-item.md) | Restrict the source modules of particular definitions |
| [`incoming(deep)`](incoming-deep.md) | Restrict the references that do not go through the public entry |
| [`for(...)`](for.md) | Apply the same rules to several modules |
| [`acyclic`](acyclic.md) | Forbid dependency cycles. `depth` checks cycles between groups of modules |

## Operations

| Article | Contents |
|---|---|
| [`allow`](allow.md) | Allow the references that match |
| [`deny`](deny.md) | Deny the references that match |
| [`allow_only`](allow-only.md) | Allow the listed targets and deny the other paths of the same kind |
| [`default`](default.md) | The decision for paths that no explicit rule matches |
| [`forbid`](forbid.md) | A ban that has no exceptions |
| [`expect`](expect.md) | A temporary exception that warns when it is no longer needed |
| [`deny_transitive`](deny-transitive.md) | Forbid direct and indirect dependencies together |

## Common topics

| Article | Contents |
|---|---|
| [Rule targets](targets.md) | Path forms, `exact`, `direct`, `*`, `**`, and groups |
| [`reason`](reason.md) | Attach a reason to a rule |
| [How a reference is judged](judgment.md) | The order of checks, layers, parent rules and child exceptions, specificity, and the subtree exemption |
| [Warnings and strict checks](lints.md) | The list of declaration warnings, `check_strict`, and `--strict` |
| [What is analyzed and its limits](analysis.md) | What is read as a reference, how external paths are handled, and what can be missed or falsely reported |
| [Diagnostics and the library API](diagnostics.md) | `Diagnostic`, the output formats, `analyze`, and `inspect` |

## CLI

| Article | Contents |
|---|---|
| [`cargo import-guard check`](cli-check.md) | Check together with `cargo check` |
| [`cargo import-guard graph`](cli-graph.md) | Print rules, references, and effective decisions as diagrams and JSON |
| [`cargo import-guard explain`](cli-explain.md) | Show how one reference is judged, step by step |
| [`cargo import-guard diff`](cli-diff.md) | Report where a change loosened the constraints, compared with a base |

## Terms

The articles use the following terms. The Japanese column is the term that the [Japanese edition](ja/README.md) uses.

| English | 日本語 | Meaning |
|---|---|---|
| owner | 宣言元 | The module that rules apply to. Under `for(...)`, each selected module |
| section | 節 | `outgoing { ... }`, `incoming { ... }`, `for(...) { ... }`, or `acyclic(...)` |
| operation | 操作 | The kind of rule that you write in a section, such as `allow` or `deny` |
| target | 対象 | A path that you write as an argument of a rule |
| reference | 参照 | One use that the analysis reads from the code. It goes from the source module to the referenced definition |
| dependency | 依存 | The relation between two modules. One or more references create it |
| source module | 利用元 | The module that contains the reference |
| defining module | 定義元 | The module that contains the referenced definition |
| qualifier | 修飾子 | The `Type` part of `Type::member` |
| layer | 階層 | The rules of one owner in one direction (including its category) |
| subtree exemption | 部分木の除外 | The rules of an owner do not apply to a reference that stays inside the subtree of that owner |
| category | 分類 | What you write in the parentheses of `incoming(...)` and `outgoing(...)`: a definition kind, a usage kind, or `deep` |
| definition kind | 定義の種類 | What the referenced definition is (`trait`, `fn`, and so on) |
| usage kind | 利用の種類 | How the reference uses the definition (`implement`, `construct`) |
| scope | 範囲 | The target that you write after `item = ` in `incoming(item = ...)` |
| default | 既定 | The decision for a path that no explicit `allow` or `deny` matches |
| specificity | 具体性 | The inclusion relation between the sets of paths that two targets match. The narrower target is more specific |
| local path | 自クレート内のパス | A path that starts with `crate::` |
| external path | 外部パス | A path of another crate, which starts with `::` |
| child module | 子モジュール | A module directly under another module |
| descendant | 子孫 | A module in the subtree of another module, other than that module itself |
| declaration error | 宣言エラー | A declaration that fails to parse or to resolve |
| conflict | 競合 | Two rules that contradict each other |
| configuration | 構成 | The set of cfg values (features and target) that the analysis uses |
| fulfilled | 充足 | Some reference needs the `expect` |
| unit | 単位 | A module after `acyclic(depth = N)` collapses the deeper modules into it |
| public entry | 公開窓口 | The module that other modules go through to refer to its contents |
