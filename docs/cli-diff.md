[日本語](ja/cli-diff.md)

# cargo import-guard diff

`check` finds references that violate the declarations. A change that loosens the declarations themselves passes as long as nothing violates them.
`diff` analyses a base source tree and the current working tree, and reports where the constraints got weaker.
It is meant for CI that warns when a pull request loosens a constraint, without blocking the merge.

```sh
cargo import-guard diff --base origin/main          # compare with a git revision
cargo import-guard diff --base-dir ../base-checkout # compare with a source tree elsewhere
```

```text
Compared with base 1a2b3c4 (merge base of origin/main and HEAD)
Target: host, features: default

Loosened: 1 cause, 2 module pairs, 4 questions

src/lib.rs:3
  was: outgoing deny(crate::stores, ::web_sys)   base:src/lib.rs:3
  now: no rule
  denied -> free: 4 questions in 2 pairs
    crate::ui -> ::web_sys
    crate::ui -> ::web_sys::*
    crate::ui::editor -> ::web_sys
    crate::ui::editor -> ::web_sys::*

Tightened: 1 cause, 2 module pairs, 2 questions
  src/lib.rs:3   outgoing forbid(crate::net)   free -> forbidden: 2 questions in 2 pairs

Changed: 1
  src/lib.rs:8   acyclic() -> acyclic(depth = 1) at crate::app

Modules added: 1
  crate::extra
```

`diff` compares decisions, not the lines of `architecture!`.
It reports a change that loosens a rule whose line stays, such as removing one target from a `deny` group or narrowing a `for(...)` selector.
It does not report a rewrite that leaves every decision as it was, such as replacing a `deny` with an `allow_only` that denies the same paths.

| Option | Meaning |
|---|---|
| `--base <REV>` | The git revision of the base. `diff` compares with the merge base of `REV` and `HEAD` |
| `--base-dir <PATH>` | The source tree of the base: the directory that corresponds to the current directory |
| `--format <text\|json\|markdown\|github>` | The default is `text` |
| `-o, --output <FILE>` | Write to a file instead of standard output |
| `--fail-on-loosened` | Exit with code 3 when anything was loosened |
| Cargo target | The same as `graph` (`--manifest-path`, `-p`, `--lib`, `--bin`, `--features`, `--all-features`, `--no-default-features`, `--target`). `diff` applies it to both trees |

One of `--base` and `--base-dir` is required.

## What is compared

`diff` treats what you can ask [`explain`](cli-explain.md) as a question. It judges the same questions in both trees and compares the answers.
A question is a source module, a referenced path, and an assumption. The decision uses the same function that `check` and `explain` use.

The questions inside the crate are as follows.

- The source module is a module that both trees have.
- The referenced path is a module that both trees have, or a definition of that module that has the same path and the same definition kind in both trees. A pair whose source module is the defining module is left out.
- Beside the question without an assumption, `diff` adds a question that assumes the usage kind for each definition that `implement` or `construct` can use,
  and a question that assumes `deep` when an ancestor of the defining module declares `incoming(deep)` in either tree.

The questions about external paths are as follows.

- The source module is a module that both trees have.
- The referenced path is taken from both trees: each concrete external path written as a rule target (one without `*`), any name below it (shown as `::web_sys::*`),
  and each external path that an actual reference names. When either tree has a default for external paths, `diff` adds a crate that no rule and no reference names (`::*`).

The decision for an external path depends only on the source module and the spelling of the path, so `diff` judges a path that only one tree names in both trees.
Unlike [`graph --view effective`](cli-graph.md), `diff` does not group external paths by how the rules are written.

### Strength of an answer

`diff` gives each answer one of four strengths. A question whose strength went down is loosened, and a question whose strength went up is tightened.

| Strength | Condition |
|---|---|
| `forbidden` | A [`forbid`](forbid.md) denied one of the checks |
| `denied` | One of the checks denied (not by a `forbid`) |
| `excused` | No check denies, and one would deny with every [`expect`](expect.md) removed |
| `free` | None of the above (allowed or unconstrained) |

- An explicit allow and no constraint are the same strength, because `check` gives the same result.
- When two checks denied a question and you remove the rule of one check, the strength does not change, so `diff` does not report it.
- `diff` does not report a question with an assumption when the question without the assumption, for the same source module and path, changed in the same way. When it reports one, it marks it like `(as construct)`.

### Path constraints

Apart from the direct decisions, `diff` compares two kinds of rules by their presence.

- [`deny_transitive`](deny-transitive.md): for each pair of modules that both trees have, `diff` compares whether a rule applies. A pair that lost its rule is loosened, and the reverse is tightened.
- [`acyclic`](acyclic.md): for each module that both trees have, `diff` compares whether the module declares it. When only `depth` changed, `diff` reports it under `Changed`, as neither loosened nor tightened.
  A different unit can find more cycles or fewer.

### Modules that only one tree has

`diff` does not compare a module that only one tree has, as a source module or as a defining module. It lists the names under `Modules added` and `Modules removed`, and does not count them as loosened.
A renamed or moved module appears as a removed module and an added module.

## The base

The current side is always the working tree, including uncommitted changes.

- `--base-dir <PATH>` does not use git. Use it with another VCS, or when CI checks out the base at another place.
  `PATH` is the directory of the base that corresponds to the current directory, and `diff` runs `cargo metadata` for the base there.
  `--manifest-path` must be a relative path, and the base resolves it from `PATH`.
- `--base <REV>` extracts the merge base of `REV` and `HEAD` into a temporary directory and compares with it.
  It compares with the merge base, not the tip of the base branch, so that a constraint that the base branch tightened after the branch point is not reported as loosened.
  The extraction uses an index file of its own, so the index, `HEAD`, the working tree, and the worktree list of the repository do not change. It does not extract the contents of submodules.
- `diff` judges both trees with the analysis and the decisions of the running version. It reads cfg like `graph`, from `rustc --print cfg` and the features, and compares one configuration per run.
- When the base has no such package or target, `diff` prints `Nothing to compare` and exits with code 0.
  When the base has no `architecture!` at all, `diff` compares it as a tree without constraints.

## How to read the output

- The first line describes the base, and the second line is the configuration. Without `--target`, the target is shown as `host`.
- Loosened questions are grouped by cause. A cause is the rule that denied in the base (`was:`) and the rule that decides that check now (`now:`, or `no rule`).
  The rules that one `for(...)` yields for several modules are one cause. Causes are sorted by the number of questions, largest first.
- The heading of a cause is a position in the current source. `diff` uses the first of these that exists: the position of the current rule; the rule with the same owner, operation, and direction that is nearest to the line of the base rule;
  a section of the `architecture!` in the module where the base rule was written; the same line of the same file as the base rule.
  If none exists, the heading is `(no position in the head)`. A position in the base has the prefix `base:`.
- For each cause, `diff` shows the count for each change of strength and up to five example questions. JSON has all of them.
  A pair is a source module and a defining module. For an external path, it is a source module and a crate.
- Each tightened cause is one line: the position, the current rule, and the counts.
- When nothing differs, `diff` prints `No change in constraints.`

## Output formats

- `text` is the format of the example above.
- `markdown` has the same contents as Markdown. It puts the loosened causes in a table and the example questions of each cause in a `<details>` element. Use it for a pull request comment or a job summary.
- `github` prints workflow commands of GitHub Actions, followed by the same contents as `text`.
  It prints one `::warning` for each loosened cause and one `::notice` for each `acyclic` whose `depth` alone changed.
  It prints at most 10 `::warning` commands. When there are more causes, the tenth is an annotation without a position that sums up the remaining causes.
  GitHub limits the number of annotations that one step shows, but the official documentation does not give the number; 10 is the number reported in the community forum.
- `json` has every question (see below).

```yaml
- uses: actions/checkout@v4
  with:
    fetch-depth: 0
- run: cargo import-guard diff --base "origin/${{ github.base_ref }}" --format github
- run: cargo import-guard diff --base "origin/${{ github.base_ref }}" --format markdown >> "$GITHUB_STEP_SUMMARY"
```

A shallow clone has no merge base. Fetch the history with `fetch-depth: 0`, or check out the base at another place and pass it to `--base-dir`.

### JSON

| Key | Contents |
|---|---|
| `format` | The version of the JSON format. Currently `1` |
| `base`, `configuration` | The description of the base, and the configuration (`target`, `features`, `all_features`, `no_default_features`) |
| `summary` | The numbers of `causes`, `pairs`, and `questions`, for `loosened` and for `tightened` |
| `loosened`, `tightened` | Arrays of causes |
| `changed` | Each `acyclic` whose `depth` alone changed: `owner`, and the arrays of rules `base` and `head` |
| `added_modules`, `removed_modules` | The modules that only one tree has |

A cause has `subject` (`"direct"`, `"transitive"`, or `"acyclic"`), `base` and `head` (a rule, or `null`), `position` (`{"file", "line"}`, or `null`), `pairs`, and `changes`.
A rule is `{"side", "id", "owner", "declaration", "location": {"file", "line", "column"}, "reason"}`, where `side` is `"base"` or `"head"`. An `id` is valid only inside its tree.
Each element of `changes` has `source`, `target`, `module` (the defining module, or `null` for an external path), `kind`, `assume` (`"implement"`, `"construct"`, `"deep"`, or `null`),
`before`, and `after` (strengths). For `transitive`, `target` is the module reached. For `acyclic`, `source` and `target` are the owner.

From the library, call `import_guard_build::diff(&base, &head)` with two results of `inspect` to get the same contents as a `Diff`.
It returns `Err` when the declarations of either are invalid (`Analysis::valid` is `false`).

## Exit codes

| Code | Case |
|---|---|
| 0 | The trees were compared. The code is 0 even when something was loosened, unless you pass `--fail-on-loosened` |
| 1 | The target cannot be resolved (`cargo metadata` fails, `--base` cannot be resolved or extracted, `--base-dir` does not exist) |
| 2 | Bad arguments, or the declarations of either tree are invalid (`diff` prints which tree and the declaration errors to standard error) |
| 3 | You passed `--fail-on-loosened` and something was loosened |

## Run time

For a crate with about 50,000 module pairs, `cargo import-guard diff --base HEAD` took about 2.7 seconds of wall-clock time for two analyses and the comparison, and used about 140 MB of memory at most
(release build, two runs, in the same environment as the measurements in [Setup and build time](setup.md)).

## Limitations

- `diff` detects what `check` detects. It does not detect what `check` cannot, such as a reference through a re-export or through the arguments of a macro.
- `diff` does not look at changes outside the declarations. It does not report a change of `check_strict` to `check` in build.rs, or the removal of `--strict` from the CI arguments.
- A change that adds a new module with loose declarations, instead of loosening an existing module, appears only under `Modules added`.
- `diff` does not compare the decisions of a renamed or moved module.
- One run compares one configuration of one crate. Of the declarations that cfg switches, `diff` compares only those that are active in that configuration.
  For a crate whose declarations change with the target or the features, run `diff` several times with different `--target` and `--features`.
- `diff` compares only the external paths that appear in rules and references.
- There is no way to approve an intended loosening and silence the warning.
- The scope of the analysis and the handling of the Cargo target are the same as `graph`.
