[日本語](ja/acyclic.md)

# acyclic

`acyclic()` forbids dependency cycles between the owner and its descendants. `acyclic(depth = N)` looks for cycles between groups of modules.

```rust
// src/components/mod.rs
import_guard::architecture! {
    acyclic();
}
```

It is a violation when, among the owner and its descendants, you can follow dependencies from a module back to the same module.
For example, `app → issue → component_request → app` is a violation.
Reversing the last reference, so that it becomes `app → component_request`, removes the cycle.
To check the whole crate, put the declaration in the root. `for(components) { acyclic(); }` also sets the scope.

The check uses the detected dependencies on defining modules, from ordinary references and from re-exports.
A parent-child relation alone is not a dependency. References inside one module and paths that go outside the scope are excluded.
The check runs even when the direct dependencies are allowed. For each group of modules that can reach one another, it reports one example of a cycle, with the position of each reference.

- Write it directly in `architecture!` or inside `for(...)`. You cannot write it inside an `outgoing` or `incoming` block.
- `allow` and `expect` do not lift a violation of `acyclic`.
- You can attach a [`reason`](reason.md). The reason is shown before the steps of the path.
- A module without child modules cannot contain a cycle, so the rule produces an [`ineffective_rule`](lints.md) warning there.

## Look for cycles between groups of modules (depth)

`acyclic()` looks at modules one by one. With the following dependencies, no module is in a cycle,
but `a` and `b` depend on each other.

```mermaid
flowchart LR
    subgraph A[Layer A]
        A1[a::one]
        A2[a::two]
    end
    subgraph B[Layer B]
        B1[b::one]
        B2[b::two]
    end
    A1 --> B1
    B2 --> A2
```

`acyclic(depth = N)` collapses the modules deeper than N levels below the owner into the modules at level N, and then looks for cycles.

```rust
// src/lib.rs
import_guard::architecture! {
    acyclic(depth = 1);
}
```

```text
crate::a -> crate::b -> crate::a violates acyclic(depth = 1) at src/lib.rs:2
  src/a/one.rs:3: crate::a::one -> crate::b::one
  src/b/two.rs:5: crate::b::two -> crate::a::two
```

- N is an integer literal of 1 or more. `depth = 0`, a negative number, a literal with a suffix (`1usize`), and a value that is not an integer are declaration errors.
- You can combine it with `reason`, in either order (`acyclic(depth = 1, reason = "...")`, `acyclic(reason = "...", depth = 1)`).
  Writing the same name twice is a declaration error.
- The units that are checked are the owner itself, each descendant down to level N, and the deeper modules collapsed into
  their module at level N. In the root with `depth = 1`, the units are `crate`, `crate::a` (which contains `crate::a::one` and `crate::a::two`), and `crate::b`.
- Only references whose two ends are both in the subtree of the owner are used. A reference whose two ends fall into the same unit after collapsing is not used.
  Otherwise the check is the same as `acyclic()`: it counts direct dependencies even when they are allowed, and it includes re-exports.
- The path on the first line consists of the units after collapsing. Each step shows one actual reference that creates the step, with the module that makes the reference and the module that it refers to.
  When a step has several references, the one with the earliest position (by file, line, then column) is shown. `acyclic()` chooses by the same criterion.
- `acyclic()` and `acyclic(depth = N)` are separate checks, and neither contains the other. A cycle inside one unit (`a::one → a::two → a::one`)
  is invisible to `depth = 1`, and a cycle between units like the one in the diagram is invisible to `acyclic()`.
  To check both, write them side by side, as in `acyclic(); acyclic(depth = 1);`. Several `acyclic` rules in one declaration are separate rules.
- The owner itself is also a unit. In the root, `pub use a::X;` in `lib.rs` together with a reference to `crate::Error` from inside `a`
  forms a cycle. The same holds for `acyclic()`.
- `for(features) { acyclic(depth = 1); }` looks for cycles among the children of `features`. Paths that go outside `features` are not counted.

`RuleInfo::depth` of `inspect` is N (`None` for `acyclic()` and for other rules). `PathViolation::path` is the sequence of units after collapsing.
`PathViolation::steps` holds, for each step, the pair of the actual module that makes the reference and the module that it refers to. For `acyclic()` and `deny_transitive`, the steps equal the adjacent pairs of `path`.

## Display in graph

`acyclic()` and `acyclic(depth = N)` have no decision for a pair of modules. [`cargo import-guard graph`](cli-graph.md) shows them as node annotations and violation paths.
