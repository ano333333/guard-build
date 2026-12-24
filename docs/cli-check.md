[日本語](ja/cli-check.md)

# cargo import-guard check

`cargo import-guard check` replaces the `check` function of build.rs. It hooks into the rustc invocations of Cargo and runs the check there.
You need no build.rs and no build dependency on import-guard-build. The normal dependency on import-guard is still needed for the declaration macro.

```sh
cargo install --path cargo-import-guard
cargo import-guard check                       # check together with cargo check
cargo import-guard check --strict              # warnings are errors too (like check_strict)
cargo import-guard check -- --workspace --features native
cargo import-guard check -p app --release --offline
```

Every argument except `--strict` and `-h` (and everything after `--`) is passed to `cargo check` unchanged.
You can use `--manifest-path`, `-p`, `--workspace`, `--features`, `--all-features`, `--no-default-features`,
`--target`, `--release`, `--profile`, `--offline`, `--locked`, `--frozen`, `--message-format`, and others.
The exit code is the exit code of `cargo check`.

The command runs `cargo check` with itself as `RUSTC_WORKSPACE_WRAPPER`, and receives the rustc invocations that compile
the workspace members. For each invocation it works as follows.

- It analyzes only the libraries and binaries of workspace members. For a `--test` test harness,
  examples, benches, integration tests, build scripts, proc-macro crates, and queries such as `-vV` and `--print`,
  it only runs rustc with the arguments, input, and output unchanged. Like the `check` function of build.rs, it excludes test.
- It first runs the real rustc with the same arguments. If the compilation fails, it does not analyze and exits with that exit code.
- If the compilation succeeds, it derives the input of the analysis from the command line: the input file, `--crate-name`, `--crate-type`, `--cfg` (including `feature="..."`),
  `--extern`, `--target`, `-C opt-level`, and others. It gets the target cfg by running
  `rustc --print cfg` with the same options, so the result also reflects whether `debug_assertions` is set under `--release`.
  It reads response files (`@path`) too.
- It prints a violation as an `error` in the same JSON format as rustc, and a warning as a `warning` (an `error` under `--strict`).
  Cargo shows and counts them like ordinary compiler diagnostics, and an editor can jump to the position in `spans`.
  `code.code` is the kind of diagnostic, such as `import_guard::outgoing` or `import_guard::unused_allow`.
  The primary span is the line and column of the primary position of the diagnostic (the reference, for a violation). `byte_start` and `byte_end` are found by reading the file (0 if the file cannot be read).
  The position of the rule and each step of a path go into `children` with `level: "note"` and a span.
  The reason of a rule (`reason = "..."`) goes into `children` with `level: "note"` and `message: "reason: ..."`, without a span,
  and is rendered as a `= reason: ...` line. The rendered form is as follows.

  ```text
  error[import_guard::outgoing]: crate::widgets::editor -> crate::stores::Store violates outgoing deny(crate::stores)
    --> src/widgets/editor.rs:24:5
     = note: rule defined at src/widgets/mod.rs:8:9
     = reason: The UI changes state through a Request
  ```

  A failure of the analysis itself (the target cfg cannot be read, or a panic during the analysis) is an `error: import-guard: ...` without a `code`.
  If there are violations, the command fails that rustc invocation, so `cargo check` fails too.
- A crate without declarations is a normal member, and `no_declarations` is not reported for it.
  If no `.rs` file under the crate directory contains the string `architecture`, the analysis is skipped (less than 1 ms per crate).

With `IMPORT_GUARD_TIMINGS=1`, the command prints the analysis time of each crate.

## Caching and reruns

- Cargo does not call rustc again for a crate that has not changed. It replays the saved diagnostics.
  Warnings are therefore shown again on the second and later runs of `cargo import-guard check`.
  A crate with violations counts as a failed compilation, so it is checked again on every run, even without changes.
- When you change the source, the crate is recompiled and checked again.
- Whether `--strict` is set, and the import-guard executable (its version and modification time), are appended to the dep-info that rustc writes,
  as environment variable dependencies of the same kind as `env!`. Cargo compares them, so the check reruns automatically when you add or remove `--strict` and
  when you update import-guard.
- Cargo includes the path of the workspace wrapper in the hash of the member artifacts.
  The artifacts of `cargo import-guard check` are therefore stored apart from those of plain `cargo check`, `cargo build`, and `cargo clippy`,
  and none of these commands causes a recompilation for another (the artifacts of dependency crates are shared). The first run compiles the members separately.

## Limits

- The command runs only `cargo check`. `cargo build` and `cargo test` do not run the check.
- `cargo clippy` also uses `RUSTC_WORKSPACE_WRAPPER`, so you cannot run the check together with clippy.
  If `RUSTC_WORKSPACE_WRAPPER` is already set, the command warns and replaces it.
- `RUSTC_WRAPPER` (sccache and similar tools) calls import-guard as rustc from the outside.
  When sccache returns a result from its cache, the check and its diagnostics are sometimes not reproduced, so do not combine the two.
- The check-on-save of rust-analyzer is a plain `cargo check`, so it does not run the check.
  To run the check there, set `rust-analyzer.check.overrideCommand` to `["cargo", "import-guard", "check", "--message-format=json"]`.
- The analysis takes its input from rustc, but it loads the code in the same way as the `check` function of build.rs: it loads the files under the directory of the root
  as a single Edition 2024 crate, and does not load external crates or macro expansions.
  The `--edition` of the command line is not used for the analysis.
- The command was verified on Linux. On Windows, it runs rustc as a child process and passes on the exit code.
