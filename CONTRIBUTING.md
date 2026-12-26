[日本語](CONTRIBUTING.ja.md)

# Contributing to import-guard

## Workspace layout

| Path | Crate | Contents |
|---|---|---|
| `src/` | import-guard | The declaration macro `architecture!`. The crate is `#![no_std]` and the macro expands to nothing |
| `import-guard-build/` | import-guard-build | The library that analyzes and judges. It exports `check` for build.rs, `analyze`, and `inspect` |
| `cargo-import-guard/` | cargo-import-guard | The CLI, with the subcommands `check`, `graph`, `explain`, and `diff` |
| `demo/` | guard-demo | An example of the build.rs method |
| `docs/`, `docs/ja/` | | The user documentation, in English and in Japanese |
| `specs/` | | Past implementation specs |

import-guard-build loads the checked crate with the rust-analyzer crates (`ra_ap_*`). `import-guard-build/Cargo.toml` pins their version.
`extract.rs` reads the references, `policy.rs` parses the declarations, and `evaluate.rs` judges. Most files start with a comment that describes their role.

## Development environment

The development shell of `flake.nix` provides `rustc`, `cargo`, `rustfmt`, and `clippy`.

```sh
nix develop
```

To run one command without entering the shell, prefix it with `nix develop -c`.

## Tests and Clippy

Before you submit a change, make both of these commands pass.

```sh
nix develop -c cargo test --workspace
nix develop -c cargo clippy --workspace --all-targets -- -D warnings
```

`cargo test --workspace` also builds `demo`, so it runs a check through build.rs as well.

## Fixtures and snapshots

Fixtures and snapshots verify the behavior.

- A fixture is a small crate whose root is `import-guard-build/tests/<name>/lib.rs`.
- `import-guard-build/tests/snapshots.rs` runs every fixture through `inspect` and compares the result with `import-guard-build/tests/snapshots/`.
  Each case has two snapshots. `<case>.structured` holds the decisions, and `<case>.messages` holds the error and warning text.
- If the result of a fixture depends on cfg or on extern crate names, add a variant to `VARIANTS` in `import-guard-build/tests/common/mod.rs`.
  Every fixture also runs once with the default configuration.

After you add a fixture or change behavior, regenerate the snapshots.

```sh
nix develop -c env INSTA_UPDATE=always cargo test -p import-guard-build --test snapshots
```

Then read each change in `git diff`. A change that you did not intend is a bug in the implementation.

The other tests are in these places.

| What to verify | Place |
|---|---|
| What the declaration parser accepts and rejects | The unit tests in `import-guard-build/src/policy.rs` (helper `parse(body)`) |
| Errors from resolving declarations | The unit tests in `import-guard-build/src/declare.rs` (helper `raw(owner, body)`) |
| Decisions of one feature | `import-guard-build/tests/<name>.rs`. Most of these files use the fixture of the same name |
| The CLI | `cargo-import-guard/tests/cli.rs`, which runs the real binary against a temporary Cargo package |
| The documentation | `import-guard-build/tests/docs.rs` (see below) |

## Conventions

- Build a diagnostic as an `import_guard_build::Diagnostic` value, not as a string. A `Diagnostic` has a kind (`code`), a message without positions, a `Location` (line and column), a rule, and notes.
  Convert it to text only at the point of output, through `display_lines`. `display_lines` prints each distinct text once.
- Get the position of a rule from `Origin::locate(span)` in `policy.rs`. The position of a rule is the token of its operation name, not the `architecture!` call.
  For a parse error about a token that the parser has already consumed, use the span of that token. `input.error` points at the next token.
- `check` and `explain` decide with the same function in `evaluate.rs`. `explain` prints the trace (`LayerTrace`) that this function records while it decides.
  When you change a decision, update this trace. Do not write a second decision procedure for `explain`.
  `diff` also asks this function, once for each question in each tree.
- Implement new syntax far enough that `graph` and `check` of cargo-import-guard display it and filter by it.

## Documentation

The documentation exists in English and in Japanese. When you change one, make the same change in the other.

| English | Japanese |
|---|---|
| `README.md` | `README.ja.md` |
| `CONTRIBUTING.md` | `CONTRIBUTING.ja.md` |
| `docs/<name>.md` | `docs/ja/<name>.md` |

- Write the specification of each section and operation in an article under `docs/`. The README holds only representative examples and links to the articles.
- Use the terms in the table of [docs/README.md](docs/README.md#terms).
- Keep every declaration example and every command example true of the real tool.

`import-guard-build/tests/docs.rs` verifies the following.

- Every relative link in `README*.md`, `CONTRIBUTING*.md`, and `docs/` points at an existing file and heading.
- `docs/` and `docs/ja/` contain articles with the same names.
- No `architecture!` declaration in the documentation is a declaration error.
- An article and its counterpart have the same headings and the same numbers of code blocks, table rows, and list items.

`import-guard-build/tests/siblings.rs` verifies that the sibling-module example in the READMEs and in `docs/for.md` matches the declaration and the real output of the `siblings` fixture.
`cargo-import-guard/tests/cli.rs` verifies that the example output in `docs/cli-explain.md` matches the real output.
