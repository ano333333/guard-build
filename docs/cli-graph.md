[日本語](ja/cli-graph.md)

# cargo import-guard graph

`cargo import-guard graph` prints the declared rules, the actual references, and the effective decisions as Mermaid, Graphviz DOT, or JSON.
It uses the same analysis and decisions as the `check` function of build.rs, through `import_guard_build::inspect`.
You do not need to change your build.rs or your dependencies.

```sh
cargo install --path cargo-import-guard   # install from this repository
cd demo
cargo import-guard graph                                    # print the rules view as Mermaid
cargo import-guard graph --view dependencies --format dot | dot -Tsvg > deps.svg
cargo import-guard graph --view effective --focus crate::data --format json
cargo import-guard graph --view effective --depth 1 --local-only   # local paths only, without external paths
```

In every view, an arrow points **from the source module to the defining module**.
An `incoming` rule is drawn as an arrow from the allowed or denied source module to the owner.
An `incoming(item = ...)` rule is drawn with the same arrow, and its label shows the scope, as in `incoming(item = crate::domain::User::new) allow_only`.

The tool prints some labels in Japanese. This article quotes them as printed and gives the meaning in parentheses at first use.

## Views

Select the view with `--view`.

| View | Content |
|---|---|
| `rules` (default) | The declared rules |
| `dependencies` | The actual references. It shows the number of references and of violations for each pair of modules |
| `effective` | The effective decision for every pair of modules and every group of external paths, whether or not a reference exists |

### rules

- A rule that matched no reference is marked "(未使用)" (unused). A rule counts as used when a reference matches its target, even if another rule decided that reference first.
- An `expect` is drawn with the same allow line as an `allow`, with the label `expect`. If it is unfulfilled, it is marked "(未充足)" (unfulfilled) in place of "(未使用)".
- A `for(...)` is shown as a hexagon node with `selects` lines to the selected modules. A `for` that matches no module is shown too.
- `allow_only()` is drawn, for each kind of path that it covers, as a dashed deny line to "(境界外の自クレート)" (local paths outside the boundary) and, in `outgoing`, to "(外部クレート)" (external crates).
- `default(...)` is drawn, for each kind of path, as a solid allow line or a dashed deny line to "(境界外の自クレート)" or "(外部クレート)".
- `acyclic()` and `acyclic(depth = N)` are shown as a note on the node, as declared.
- `forbid` is a thick dark red dashed line (the JSON `style` is `forbid`). `deny_transitive` is a thick purple dashed line.

### dependencies

- A pair with violations is a thick red line.
- Each step of a violation path of `acyclic()`, `acyclic(depth = N)`, and `deny_transitive` is annotated too.
- A step of `acyclic(depth = N)` is annotated on the pair of the actual source module and referenced module that make the step, not on the units after collapsing.

### effective

- The view judges outgoing, incoming, outgoing(kind), and incoming(kind), with the parent rules and specificity, and classifies the whole pair as "明示許可" (explicitly allowed), "一部明示許可" (partly explicitly allowed), "混在" (mixed), "禁止" (denied), or "制約なし" (unconstrained).
- It also shows the breakdown by direction, for example `[in:許可 out(fn):禁止 in(inherent):禁止]` (許可 is allowed, 禁止 is denied). In the breakdown by category, `out(kind)` and `in(kind)` tell the directions apart.
- It shows the breakdown by usage kind too (`out(construct)`, `in(implement)`, and so on), but does not include it in the classification of the whole pair.
- For `incoming(item = ...)`, it combines the decisions of the scopes that match the definitions and shows them as `in(item)`, and includes them in the classification of the whole pair (the JSON `direction` is `incoming(item)`).
- For `incoming(deep)`, it shows `in(deep)` only on pairs whose defining module is a proper descendant of the owner, and does not include it in the classification of the whole pair.
- A `deny_transitive` constraint is a purple dashed line. The actual violation paths of `acyclic()` and `deny_transitive` are thick red lines. Both are separate from the lines of the direct decisions.

## How effective is judged

In `effective`, the decision is made as if each of the following were referenced once: the defining module itself, and each item defined in it (structs, enums and variants, traits and their items, inherent associated items, functions, and so on).
For example, a pair in which the type can be used but `User::new()` is denied is "混在".
External paths are grouped by the longest concrete external path written in a rule, or by the crate name if there is none.
External crates are not loaded, so the external paths and their grouping are a heuristic estimate from the `use` items and the spelling of paths.
The view judges the path itself, an arbitrary name under it (except for a path written only with `exact`), and the paths actually referenced.
When there is a default for external paths (`default(external, ...)`, `default(deny)` and similar, an `allow_only` that includes an external path, or an empty `allow_only()` in `outgoing`),
the crates that appear in neither the rules nor the references are judged as the group `::*`.
An allow or a deny by a `default` counts as "明示許可", "禁止", and so on, just like an explicit rule.
A hypothetical reference has no usage kind, so `implement` and `construct` rules are not included in the decision of the whole pair.
Instead, the breakdown by usage kind is added only to pairs whose defining module has a matching definition.
For `implement` the matching definitions are traits. For `construct` they are structs, unions, and enums (with their variants, and including enums without variants). The breakdown shows the decision for using that definition in that way.
For `incoming(item = ...)`, for each definition that is judged, the decisions of the scopes that match the definition are included in the decision of the whole pair.
With `--kind`, the scopes that match definitions of that kind are still included.
The `in(item)` breakdown is added only to pairs in which a scope allows or denies some definition.
A hypothetical reference has no written path either, so `incoming(deep)` rules are not included in the decision of the whole pair.
Instead, the `in(deep)` breakdown is added to pairs whose defining module is a proper descendant of the owner of an `incoming(deep)`.
It is the decision for a reference that names the defining module (`defining module::name`). In a pair whose source module is inside the subtree of the owner, it is "制約なし".
Without `--include-unconstrained`, a pair with no constraint and no reference is not drawn.

## JSON

Each element of the JSON `rules` has its default in `default`, such as `{"action": "deny", "domains": ["local"]}`.
For an `allow_only`, it is the `deny` default that the shorthand sets. For a rule without a default, it is `null`.
`reason` is the string of the `reason = "..."` of the rule, or `null` if there is none. The Mermaid and DOT labels do not show reasons.
`excused` is the number of checks in which the `expect` was fulfilled, and 0 for rules other than `expect`.
`depth` is the N of `acyclic(depth = N)`, and `null` for `acyclic()` and for other rules.
A violation path (each element of `paths`) has the path in `path` (for `acyclic(depth = N)`, the units after collapsing), the actual source module and referenced module of each step in `steps`
(`{"from": ..., "to": ...}`), and the reference position of each step in `locations`.
A reference (each element of `samples` in dependencies) has the definition kind in `kind`, the usage kind in `usage` (`"implement"`, `"construct"`, or `null` if there is none), and
in `named` the array of modules that the written path names (outermost first, empty if there are none).

## Filters

Filters apply to the original paths. After that, `--depth` collapses modules.
For example, `--focus crate::ui::editor --depth 1` keeps only the lines of editor and draws them as `crate::ui`.

| Option | Effect |
|---|---|
| `--depth N` | Collapses modules deeper than N levels below `crate`. If the collapsed pairs have different decisions, the result is "混在" |
| `--focus crate::domain` | Keeps only the lines that touch that module or its descendants |
| `--kind CATEGORY` | Narrows the output to the given categories (see below) |
| `--deny-only` | Shows only the rules that include a deny (all except `allow`, `expect`, and `default(..., allow)`), the references with violations, the "禁止" and "混在" pairs, and the transitive constraints |
| `--violations` | Shows only the rules actually violated, the pairs with violations, and the violation paths. Violations are counted from the references narrowed by `--kind` and `--local-only`. In dependencies, the reference count of a pair with violations is the total, including references that are not violations |
| `--local-only` | Removes the nodes and lines of external paths from every view. Use it when a large crate hits the Mermaid limit on lines (500 by default) |
| `-o FILE` | Writes to a file in place of standard output |

### --kind

`--kind` takes categories. You can give several, as in `--kind inherent,macro`, and the output keeps what matches any of them.

| Categories you can give | Values |
|---|---|
| Definition kinds | `trait`, `inherent`, `fn`, `struct`, `enum`, `union`, `type`, `const`, `static`, `macro` |
| Usage kinds | `implement`, `construct` |
| Other | `deep` |

For every category, rules shows the rules without a category and the `incoming(...)` and `outgoing(...)` rules of the matching category. It leaves out `incoming(item = ...)` rules.

With a definition kind:

- dependencies shows only the references to definitions of that kind.
- effective shows only the decisions for definitions of that kind.

With a usage kind:

- dependencies is narrowed to the references of that usage.
- effective shows the decisions for the definition kinds that the usage applies to. For `implement` it is `trait`. For `construct` they are `struct`, `enum`, and `union`.

With `deep`:

- rules keeps the `incoming(deep)` rules.
- dependencies is narrowed to the references that went through an `incoming(deep)` check (the references that have `incoming(deep)` in `checks`).
  A reference that names a descendant module, but to which no `incoming(deep)` applied, is not included.
- `deep` does not select a definition kind, so with `deep` alone, effective judges the same pairs as without `--kind`.

## Which Cargo target is analyzed

The target is selected with `cargo metadata`. You can give `--manifest-path`, `-p/--package`, `--lib`, and `--bin NAME`.
Without them, the command analyzes the library of the package in the current directory, or the only binary if there is no library.
The cfg comes from `rustc --print cfg` (change the target with `--target TRIPLE`) and from the features of the package,
derived from `--features`, `--all-features`, and `--no-default-features`. Like the `check` function called from build.rs, it excludes test.

The external crate names are the normal dependencies only, taken from `resolve.nodes[].deps[].name` (the name used in code, including aliases)
of the dependencies resolved by `cargo metadata --offline --locked` (with the given features).
The command does not use the network and does not rewrite Cargo.lock. If the dependencies cannot be resolved, because Cargo.lock is missing, needs an update,
or the source of a dependency is not fetched, the command uses the declared dependency names (the alias, or the package name with `-` replaced by `_`) and
says so on standard error. In this case, a dependency whose package name differs from its library name is not treated as an external crate.
When a binary is analyzed, the library of the same package is added too. The `cargo metadata` run for the resolution takes a few hundred ms.

## Limits

- The scope and precision of the analysis are the same as for `check` (it loads a single crate, does not load external crates, does not cover macro expansion completely, and so on).
  However, it narrows external paths by the external crate names, so its external paths agree with `cargo import-guard check` and can be fewer than with the `check` function of build.rs.
- Features are resolved only through the implications inside `[features]` of the target package. Features of dependencies and `dep:` activations do not affect the cfg.
  You cannot select a profile (as with `--release`), and `debug_assertions` and similar settings follow the defaults of `rustc --print cfg`.
- If the declarations have errors or conflicts, decisions cannot be shown. rules and dependencies are still drawn, but without decisions and without the unused marks, and the errors are printed to standard error.
- The effective decisions are for the existing definitions and hypothetical references. They do not distinguish paths inside macros and attributes, or the route of a re-export itself.
  A module without a definition of the kind given by `--kind` is judged by a hypothetical definition of that kind.
- The purple line of `deny_transitive` is a constraint: a path there would be denied if it existed. An actual violation is shown as a red violation path.
- `acyclic()` and `acyclic(depth = N)` have no decision for a pair, so they are shown only by the note on the node (`acyclic()`, `acyclic(depth = 1)`) and by violation paths. With `--kind`, the violation paths are not shown.
- For a large crate, drawing every pair of effective makes a large diagram. Narrow it with `--depth`, `--focus`, and `--local-only`.
