[日本語](ja/setup.md)

# Setup and build time

## Add the declaration macro

Add import-guard to the normal dependencies of the crate that you check. The `architecture!` macro is in this crate.
Write a declaration in each module ([Writing declarations](architecture.md)).

## Two ways to run the check

There are two ways to run the check. The declarations and the decisions are the same in both.

| Way | Preparation | When the check runs |
|---|---|---|
| build.rs | Add import-guard-build to the build dependencies and call `check` from build.rs | Each time build.rs runs: `cargo build`, `cargo check`, `cargo test`, and so on |
| CLI | Run `cargo install --path cargo-import-guard` once. No build.rs and no build dependency are needed | When you run `cargo import-guard check` ([cargo import-guard check](cli-check.md)) |

With build.rs, the rust-analyzer crates that import-guard-build depends on (`ra_ap_*`) are compiled as build dependencies of the project that you check.
The first build, and each build after `cargo clean` or a dependency update, takes that much longer.
To avoid this cost, use the CLI. With the CLI, `ra_ap_*` is compiled once at installation and is not part of the project build.

## With build.rs

Add import-guard to the normal dependencies and import-guard-build to the build dependencies, and call the following in the main function of build.rs.

```rust
import_guard_build::check("src/lib.rs");
```

- Call it once for each crate root. For a binary, pass `"src/main.rs"`.
- The build fails if there are violations or declaration errors. Warnings are shown as Cargo warnings. To make warnings errors too, use `check_strict` ([Warnings and strict checks](lints.md)).
- The Rust files under the parent directory of the root are loaded as a single crate. Put the root in a src directory of its own ([What is analyzed and its limits](analysis.md)).
- The [demo](../demo/) crate is a working example.

## With the CLI

```sh
cargo install --path cargo-import-guard
cargo import-guard check
```

You need no build.rs and no build dependency on import-guard-build. The normal dependency on import-guard is still needed for the declaration macro.
[`cargo import-guard check`](cli-check.md) describes the usage.

## Measured times

These are the results measured on the [demo](../demo/) crate of this repository (39 lines, two declarations). The numbers depend on the date and the environment of the measurement. Read them as a guide.

| Item | Median | Range of 3 runs |
|---|---|---|
| First build with build.rs (`cargo build -p guard-demo`, 142 crates) | 30.4 s | 29.7 to 30.8 s |
| First build without build.rs (the baseline, 2 crates) | 0.11 s | 0.11 to 0.12 s |
| Rebuild with build.rs (one line of `demo/src/lib.rs` changed) | 0.09 s | 0.09 to 0.55 s |
| Rebuild without build.rs (the same change) | 0.05 s | 0.05 to 0.21 s |
| CLI installation (`cargo install --path cargo-import-guard`, release, 141 crates) | 47.4 s | 47.0 to 54.4 s |
| First check with the CLI (`cargo import-guard check -p guard-demo`) | 0.17 s | 0.15 to 0.18 s |
| Check with the CLI (after a one-line change) | 0.08 s | 0.08 to 0.09 s |
| Plain `cargo check -p guard-demo` (first / after a one-line change) | 0.12 s / 0.05 s | 0.11 to 0.12 s / 0.05 s |

- The first build with build.rs takes about 30 seconds longer than the baseline. Almost all of the difference is the compilation of `ra_ap_*` and their dependencies.
  In `cargo build --timings`, the slow crates are `ra_ap_hir_ty` (10.6 s), `ra_ap_hir_def` (6.3 s), `ra_ap_hir` (2.6 s),
  `syn` (2.3 s), and `ra_ap_ide_db` (2.0 s), and compiling and linking the build.rs of demo takes 2.2 s.
  `ra_ap_hir_def`, `ra_ap_hir_ty`, `ra_ap_hir`, `ra_ap_ide_db`, import-guard-build, and build.rs depend on each other in this order, each on the one before.
  Cargo starts the next crate when the metadata of the previous crate is ready, so parts of the chain overlap.
  Even so, the time from the first start to the last end of this chain was about 22 of the 30 seconds. Times with a different number of cores were not measured.
- In the rebuild, rerunning build.rs (with the analysis) took 0.02 s (measured once with `--timings`). This is because demo is small. The analysis time grows with the size of the crate (see the reference values below).
- The check with the CLI took only 0.03 to 0.05 s longer than a plain `cargo check`. The analysis times printed by `IMPORT_GUARD_TIMINGS=1` were
  14 to 19 ms for demo and 11 to 16 ms for the root crate of the workspace (import-guard, 7 lines), which is checked at the same time.
- As a reference for a larger crate, checking import-guard-build of this repository itself (19 files, about 9,300 lines, no declarations) with
  `cargo import-guard check -p import-guard-build` took 93 ms of analysis time (range of 3 runs: 90 to 94 ms), and
  the whole command after a one-line change took 0.24 s. `cargo import-guard graph --manifest-path import-guard-build/Cargo.toml --format json` takes 0.17 s.

The measurement conditions are as follows.

| | |
|---|---|
| Date | 2026-12-25 |
| CPU | AMD Ryzen 9 9900X (12 cores, 24 threads), 60 GB of memory |
| OS | NixOS 26.05, Linux 6.18.33 |
| Toolchain | rustc 1.99.1, cargo 1.99.0 (the `nix develop` development shell) |
| Profile | dev (`cargo build`). build.rs and build dependencies are unoptimized, as is the Cargo default. This workspace sets `[profile.dev] debug = 0`. `cargo install` uses release |
| Runs | 3 for each item. The table values are the median of the wall-clock time (from the start to the end of the command) |
| Not included | Downloading dependency crates (measured with the crates already fetched and with `CARGO_NET_OFFLINE=true`), and caches such as `RUSTC_WRAPPER` |
| Other load | During the measurement, unrelated processes used a little more than one core |

## How to measure

Make two working copies of the repository. One is unchanged. In the other, delete `demo/build.rs` and the `[build-dependencies]` of `demo/Cargo.toml`.
Run every command inside `nix develop`, at the root of the copy.

```sh
# With build.rs (the unchanged copy)
rm -rf target && time cargo build -p guard-demo           # first build
echo '// edit' >> demo/src/lib.rs && time cargo build -p guard-demo   # rebuild
rm -rf target && cargo build -p guard-demo --timings      # breakdown (target/cargo-timings/cargo-timing.html)

# CLI installation (the unchanged copy)
rm -rf target && time cargo install --path cargo-import-guard --root /tmp/import-guard-root
export PATH=/tmp/import-guard-root/bin:$PATH

# Baseline and CLI (the copy without build.rs)
rm -rf target && time cargo build -p guard-demo
rm -rf target && time env IMPORT_GUARD_TIMINGS=1 cargo import-guard check -p guard-demo
echo '// edit' >> demo/src/lib.rs && time env IMPORT_GUARD_TIMINGS=1 cargo import-guard check -p guard-demo

# A larger crate (the unchanged copy. The first run spends about 19 seconds on cargo check of the dependencies)
cargo import-guard check -p import-guard-build
echo '// edit' >> import-guard-build/src/lib.rs && time env IMPORT_GUARD_TIMINGS=1 cargo import-guard check -p import-guard-build
```

If you run `cargo import-guard check` while build.rs is still in place, `cargo check` compiles `ra_ap_*` for build.rs.
To avoid the build time with the CLI, remove the `check` call in build.rs and the build dependency on import-guard-build.
