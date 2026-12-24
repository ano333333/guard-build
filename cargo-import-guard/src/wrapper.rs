//! Wrapper mode: Cargo starts this binary as `RUSTC_WORKSPACE_WRAPPER`, once for each
//! rustc invocation of a workspace member, with the rustc path and its arguments.
//!
//! Invocations that are not analysed are handed to rustc unchanged. An analysed one runs
//! rustc first; only when it succeeds is the crate analysed with its exact cfg and extern
//! crates, the diagnostics written as rustc would, and the process fails on import-guard
//! errors (and on warnings under `--strict`).
use crate::{
    cfg, diagnostic,
    invocation::{self, Invocation},
};
use import_guard_build::{Diagnostic, Level};
use std::{
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Instant,
};

/// Set by `cargo import-guard check` to this binary's identity: wrapper mode is on when it
/// is present. Its value changes with the binary, so Cargo re-runs analysed crates after
/// an upgrade (see [`track`]).
pub const MARKER: &str = "IMPORT_GUARD_WRAPPER";
/// `1` when warnings fail the build.
pub const STRICT: &str = "IMPORT_GUARD_STRICT";
/// When set, print the time spent on each analysed crate.
pub const TIMINGS: &str = "IMPORT_GUARD_TIMINGS";

/// Whether this process was started by Cargo as the workspace wrapper.
pub fn active(args: &[OsString]) -> bool {
    std::env::var_os(MARKER).is_some()
        && args
            .get(1)
            .is_some_and(|a| a != "import-guard" && a != "-h")
}

/// Hand the invocation to rustc and take over its exit status.
fn forward(rustc: &OsString, args: &[OsString]) -> ExitCode {
    let mut command = Command::new(rustc);
    command.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        eprintln!(
            "error: import-guard: cannot run {}: {error}",
            rustc.display()
        );
        ExitCode::from(101)
    }
    #[cfg(not(unix))]
    match command.status() {
        Ok(status) => exit(status),
        Err(error) => {
            eprintln!(
                "error: import-guard: cannot run {}: {error}",
                rustc.display()
            );
            ExitCode::from(101)
        }
    }
}

fn exit(status: std::process::ExitStatus) -> ExitCode {
    match status.code() {
        Some(code) => ExitCode::from(code.clamp(0, 255) as u8),
        None => ExitCode::from(101),
    }
}

/// `args` are the wrapper's arguments: the rustc path, then rustc's.
pub fn main(args: Vec<OsString>) -> ExitCode {
    let rustc = args[1].clone();
    let rest = &args[2..];
    let strings: Option<Vec<String>> = rest.iter().map(|a| a.clone().into_string().ok()).collect();
    let Some(invocation) = strings
        .and_then(|s| invocation::expand(&s).ok())
        .map(|s| Invocation::parse(&s))
    else {
        return forward(&rustc, rest);
    };
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    if invocation.skip_reason(manifest.as_deref()).is_some() {
        return forward(&rustc, rest);
    }
    let status = match Command::new(&rustc).args(rest).status() {
        Ok(status) => status,
        Err(error) => {
            eprintln!(
                "error: import-guard: cannot run {}: {error}",
                rustc.display()
            );
            return ExitCode::from(101);
        }
    };
    if !status.success() {
        return exit(status);
    }
    track(&invocation);
    let strict = std::env::var_os(STRICT).is_some_and(|v| v == "1");
    let start = Instant::now();
    let outcome = analyse(&rustc, &invocation, strict);
    if std::env::var_os(TIMINGS).is_some() {
        eprintln!(
            "import-guard: {} ({}): {} in {:.1} ms",
            invocation.crate_name.as_deref().unwrap_or("?"),
            invocation
                .input
                .as_deref()
                .unwrap_or(Path::new("?"))
                .display(),
            match outcome {
                Ok(true) => "analysed",
                Ok(false) => "skipped, no architecture! in the sources",
                Err(_) => "analysed, failing the build",
            },
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    match outcome {
        Ok(_) => ExitCode::SUCCESS,
        Err(()) => ExitCode::FAILURE,
    }
}

/// Make Cargo re-run this unit when the import-guard binary or `--strict` changes.
///
/// Cargo decides freshness from its fingerprint, which covers the wrapper's path but not
/// its version or environment. It also reads `# env-dep:NAME=VALUE` lines from the
/// dep-info rustc writes and re-runs the unit when such a variable changes, which is how
/// `env!` works. Appending the two variables here makes their values part of what Cargo
/// compares.
fn track(invocation: &Invocation) {
    let Some(path) = invocation.dep_info() else {
        return;
    };
    let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(&path) else {
        return;
    };
    let mut lines = String::new();
    for name in [MARKER, STRICT] {
        match std::env::var(name) {
            Ok(value) => {
                let value = value.replace('\\', "\\\\").replace('\n', "\\n");
                lines.push_str(&format!("# env-dep:{name}={value}\n"))
            }
            Err(_) => lines.push_str(&format!("# env-dep:{name}\n")),
        }
    }
    let _ = file.write_all(lines.as_bytes());
}

/// Whether any source file under `dir` mentions `architecture`, the only way to declare
/// rules. The analyzer loads the same files.
fn mentions_architecture(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return true;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() => mentions_architecture(&path),
            Ok(_) if path.extension().is_some_and(|e| e == "rs") => std::fs::read(&path)
                .map_or(true, |bytes| {
                    bytes.windows(12).any(|w| w == b"architecture")
                }),
            _ => false,
        }
    })
}

/// Analyse the crate and print its diagnostics. Ok(false) when it has no declarations to
/// check; Err when the build must fail.
fn analyse(rustc: &OsString, invocation: &Invocation, strict: bool) -> Result<bool, ()> {
    let input = invocation
        .input
        .as_deref()
        .expect("analysed invocations have an input");
    let cwd = std::env::current_dir().ok();
    let report = |found: &[Diagnostic], level| {
        let found: Vec<_> = found
            .iter()
            .map(|d| Diagnostic {
                level,
                ..diagnostic::relative(d, cwd.as_deref())
            })
            .collect();
        let lines = if invocation.json {
            found.iter().map(diagnostic::json_line).collect()
        } else {
            diagnostic::human_lines(level, &found)
        };
        for line in lines {
            eprintln!("{line}");
        }
    };
    let fail = |message: &str| eprintln!("{}", diagnostic::failure(message, invocation.json));
    let dir = input
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    if dir.as_deref().is_some_and(|d| !mentions_architecture(d)) {
        return Ok(false);
    }
    let cfg = match cfg::print(rustc, &invocation.cfg_args()) {
        Ok(text) => cfg::options(text.lines()),
        Err(error) => {
            fail(&format!("cannot read the target cfg: {error}"));
            return Err(());
        }
    };
    let options = import_guard_build::Options {
        externs: Some(invocation.extern_names().map(str::to_owned).collect()),
        warn_undeclared: false,
    };
    let analysis =
        std::panic::catch_unwind(|| import_guard_build::inspect_with(input, &cfg, &options));
    let analysis = match analysis {
        Ok(analysis) => analysis,
        Err(panic) => {
            let text = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("unknown panic");
            fail(&format!("analysis failed: {text}"));
            return Err(());
        }
    };
    report(&analysis.errors, Level::Error);
    // --strict turns each warning into an error.
    let level = if strict { Level::Error } else { Level::Warning };
    report(&analysis.warnings, level);
    if analysis.errors.is_empty() && (!strict || analysis.warnings.is_empty()) {
        Ok(true)
    } else {
        Err(())
    }
}
