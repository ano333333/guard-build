//! A rustc command line as Cargo writes it, reduced to the inputs of an analysis. This is
//! the only place that knows how import-guard gets invoked; the analysis itself takes the
//! [`Invocation`] fields, so another front end (a rustc driver) can supply the same ones.
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// One `--extern` entry: `name`, `name=path`, or either with options such as
/// `priv:` or `noprelude:`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extern {
    pub name: String,
    pub path: Option<PathBuf>,
    /// The options before the name, such as `priv` or `noprelude`.
    pub options: Vec<String>,
}

impl Extern {
    fn parse(value: &str) -> Self {
        let (head, path) = match value.split_once('=') {
            Some((head, path)) => (head, Some(PathBuf::from(path))),
            None => (value, None),
        };
        let mut parts: Vec<_> = head.split(':').map(str::to_owned).collect();
        let name = parts.pop().unwrap_or_default();
        Self {
            name,
            path,
            options: parts,
        }
    }

    /// Whether the crate joins the extern prelude, so that paths can name it.
    pub fn in_prelude(&self) -> bool {
        !self.options.iter().any(|o| o == "noprelude")
    }
}

#[derive(Clone, Debug, Default)]
pub struct Invocation {
    /// The source file compiled, if any; `-` for stdin.
    pub input: Option<PathBuf>,
    pub crate_name: Option<String>,
    pub crate_types: Vec<String>,
    pub edition: Option<String>,
    /// Every `--cfg` value, such as `feature="std"` or `docsrs`.
    pub cfgs: Vec<String>,
    pub externs: Vec<Extern>,
    pub target: Option<String>,
    pub sysroot: Option<String>,
    /// `-C key=value` options, in order.
    pub codegen: Vec<String>,
    /// `--emit` kinds, such as `dep-info` or `metadata=path`.
    pub emit: Vec<String>,
    pub out_dir: Option<PathBuf>,
    /// `--test`: a test harness build.
    pub test: bool,
    /// `--print`, `-V`, `-vV` or `--version`: a query, not a compilation.
    pub query: bool,
    /// `--error-format=json`: diagnostics go to stderr as JSON lines.
    pub json: bool,
}

/// Options followed by a value, as rustc and Cargo pass them.
const VALUED: &[&str] = &[
    "--crate-name",
    "--crate-type",
    "--edition",
    "--cfg",
    "--check-cfg",
    "--extern",
    "--target",
    "--sysroot",
    "--codegen",
    "--emit",
    "--out-dir",
    "--print",
    "--error-format",
    "--json",
    "--cap-lints",
    "--color",
    "--diagnostic-width",
    "--remap-path-prefix",
    "--explain",
    "--force-warn",
    "--allow",
    "--warn",
    "--deny",
    "--forbid",
    "--crate-attr",
    "--env-set",
    "--extern-location",
    "--target-dir",
];

/// Short options that take a value, attached (`-Copt-level=0`) or separate (`-C opt-level=0`).
const SHORT: &[&str] = &["-C", "-L", "-l", "-o", "-A", "-W", "-D", "-F", "-Z"];

/// The arguments with every `@file` response file replaced by its lines.
pub fn expand(args: &[String]) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for arg in args {
        match arg.strip_prefix('@') {
            Some(file) => {
                let text = std::fs::read_to_string(file)
                    .map_err(|e| format!("cannot read response file {file}: {e}"))?;
                out.extend(text.lines().map(str::to_owned));
            }
            None => out.push(arg.clone()),
        }
    }
    Ok(out)
}

impl Invocation {
    /// Parse rustc arguments, without the rustc path, after [`expand`].
    pub fn parse(args: &[String]) -> Self {
        let mut inv = Invocation::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (flag, value) = if let Some((flag, value)) = arg.split_once('=')
                && flag.starts_with("--")
                && VALUED.contains(&flag)
            {
                (flag.to_owned(), Some(value.to_owned()))
            } else if VALUED.contains(&arg.as_str()) || SHORT.contains(&arg.as_str()) {
                (arg.clone(), args.next().cloned())
            } else if let Some(short) = SHORT.iter().find(|s| arg.starts_with(**s))
                && arg.len() > 2
            {
                (short.to_string(), Some(arg[2..].to_owned()))
            } else {
                (arg.clone(), None)
            };
            let value = value.unwrap_or_default();
            match flag.as_str() {
                "--crate-name" => inv.crate_name = Some(value),
                "--crate-type" => inv.crate_types.extend(value.split(',').map(str::to_owned)),
                "--edition" => inv.edition = Some(value),
                "--cfg" => inv.cfgs.push(value),
                "--extern" => inv.externs.push(Extern::parse(&value)),
                "--target" => inv.target = Some(value),
                "--sysroot" => inv.sysroot = Some(value),
                "-C" | "--codegen" => inv.codegen.push(value),
                "--emit" => inv.emit.extend(value.split(',').map(str::to_owned)),
                "--out-dir" => inv.out_dir = Some(value.into()),
                "--error-format" => inv.json = value == "json",
                "--test" => inv.test = true,
                "--print" | "-V" | "-vV" | "--version" => inv.query = true,
                "-" => inv.input = inv.input.take().or(Some("-".into())),
                other if !other.starts_with('-') && !VALUED.contains(&other) => {
                    inv.input = inv.input.take().or(Some(other.into()))
                }
                _ => {}
            }
        }
        inv
    }

    /// Why this invocation is not analysed, or None when it is: a workspace member's
    /// library or binary compiled from a source file. Queries, stdin probes, test harness
    /// builds, build scripts, proc-macro crates, examples, benches and integration tests
    /// are compiled without analysis. `manifest_dir` is the package's `CARGO_MANIFEST_DIR`.
    pub fn skip_reason(&self, manifest_dir: Option<&Path>) -> Option<&'static str> {
        let Some(input) = &self.input else {
            return Some("no source input");
        };
        if self.query {
            return Some("query");
        }
        if input == Path::new("-") {
            return Some("stdin probe");
        }
        if self.test {
            return Some("test harness");
        }
        if self
            .crate_name
            .as_deref()
            .is_some_and(|n| n.starts_with("build_script_"))
        {
            return Some("build script");
        }
        const KINDS: [&str; 6] = ["lib", "rlib", "dylib", "cdylib", "staticlib", "bin"];
        if self
            .crate_types
            .iter()
            .any(|t| !KINDS.contains(&t.as_str()))
        {
            return Some("proc-macro or other crate type");
        }
        if let Some(dir) = manifest_dir {
            let absolute = std::env::current_dir()
                .map(|cwd| cwd.join(input))
                .unwrap_or_else(|_| input.clone());
            if let Ok(relative) = absolute.strip_prefix(dir)
                && let Some(first) = relative.components().next()
                && ["examples", "benches", "tests"]
                    .iter()
                    .any(|d| first.as_os_str() == *d)
            {
                return Some("example, bench or integration test");
            }
        }
        None
    }

    /// The names paths can use for linked crates: every `--extern` in the extern prelude.
    pub fn extern_names(&self) -> impl Iterator<Item = &str> {
        self.externs
            .iter()
            .filter(|e| e.in_prelude())
            .map(|e| e.name.as_str())
    }

    /// The options that decide `rustc --print cfg`: the target, the sysroot, `--cfg`
    /// values and the codegen options that set cfgs (`debug_assertions`, `panic`,
    /// `target_feature`, `overflow_checks`, ...).
    pub fn cfg_args(&self) -> Vec<OsString> {
        const CODEGEN: &[&str] = &[
            "target-feature",
            "target-cpu",
            "opt-level",
            "debug-assertions",
            "overflow-checks",
            "panic",
            "relocation-model",
            "code-model",
            "soft-float",
        ];
        let mut args: Vec<OsString> = vec![];
        if let Some(target) = &self.target {
            args.extend(["--target".into(), target.into()]);
        }
        if let Some(sysroot) = &self.sysroot {
            args.extend(["--sysroot".into(), sysroot.into()]);
        }
        for cfg in &self.cfgs {
            args.extend(["--cfg".into(), cfg.into()]);
        }
        for option in &self.codegen {
            let key = option.split_once('=').map_or(option.as_str(), |(k, _)| k);
            if CODEGEN.contains(&key) {
                args.extend(["-C".into(), option.into()]);
            }
        }
        args
    }

    /// The dep-info file rustc writes, if `--emit` asks for one.
    pub fn dep_info(&self) -> Option<PathBuf> {
        let emit = self
            .emit
            .iter()
            .find(|e| e.split('=').next() == Some("dep-info"))?;
        if let Some((_, path)) = emit.split_once('=') {
            return Some(path.into());
        }
        let extra = self
            .codegen
            .iter()
            .find_map(|c| c.strip_prefix("extra-filename="))
            .unwrap_or_default();
        let name = self.crate_name.as_deref()?;
        let dir = self.out_dir.clone().unwrap_or_default();
        Some(dir.join(format!("{name}{extra}.d")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Invocation {
        let args: Vec<String> = line.split_whitespace().map(Into::into).collect();
        Invocation::parse(&args)
    }

    #[test]
    fn parses_a_cargo_check_command_line() {
        let inv = parse(
            "--crate-name app --edition=2021 src/lib.rs --error-format=json \
             --json=diagnostic-rendered-ansi,artifacts,future-incompat \
             --crate-type lib --emit=dep-info,metadata -C embed-bitcode=no -C debuginfo=2 \
             --cfg feature=\"std\" --check-cfg cfg(docsrs,test) \
             -C metadata=0123 -C extra-filename=-0123 --out-dir /t/deps \
             -L dependency=/t/deps --extern dep=/t/deps/libdep-1.rmeta \
             --extern priv:hidden=/t/x.rmeta --extern noprelude:alloc=/s/liballoc.rlib \
             --extern proc_macro --target x86_64-unknown-linux-gnu -Copt-level=3",
        );
        assert_eq!(inv.input.as_deref(), Some(Path::new("src/lib.rs")));
        assert_eq!(inv.crate_name.as_deref(), Some("app"));
        assert_eq!(inv.crate_types, ["lib"]);
        assert_eq!(inv.edition.as_deref(), Some("2021"));
        assert_eq!(inv.cfgs, ["feature=\"std\""]);
        assert!(inv.json && !inv.test && !inv.query);
        assert_eq!(
            inv.extern_names().collect::<Vec<_>>(),
            ["dep", "hidden", "proc_macro"]
        );
        assert_eq!(inv.externs[1].options, ["priv"]);
        assert_eq!(inv.externs[3].path, None);
        assert_eq!(inv.target.as_deref(), Some("x86_64-unknown-linux-gnu"));
        assert_eq!(
            inv.dep_info().as_deref(),
            Some(Path::new("/t/deps/app-0123.d"))
        );
        let cfg_args: Vec<_> = inv
            .cfg_args()
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect();
        assert_eq!(
            cfg_args,
            [
                "--target",
                "x86_64-unknown-linux-gnu",
                "--cfg",
                "feature=\"std\"",
                "-C",
                "opt-level=3"
            ]
        );
        assert_eq!(inv.skip_reason(None), None);
    }

    #[test]
    fn skips_everything_but_lib_and_bin_compilations() {
        for (line, reason) in [
            ("-vV", "no source input"),
            (
                "- --crate-name ___ --print=file-names --crate-type bin",
                "query",
            ),
            ("- --crate-name ___ --crate-type lib", "stdin probe"),
            ("--crate-name app src/lib.rs --test", "test harness"),
            (
                "--crate-name build_script_build build.rs --crate-type bin",
                "build script",
            ),
            (
                "--crate-name derive src/lib.rs --crate-type proc-macro",
                "proc-macro or other crate type",
            ),
        ] {
            assert_eq!(parse(line).skip_reason(None), Some(reason), "{line}");
        }
        let example = parse("--crate-name demo /p/examples/demo.rs --crate-type bin");
        assert_eq!(
            example.skip_reason(Some(Path::new("/p"))),
            Some("example, bench or integration test")
        );
        let bin = parse("--crate-name app /p/src/main.rs --crate-type bin");
        assert_eq!(bin.skip_reason(Some(Path::new("/p"))), None);
    }

    #[test]
    fn response_files_are_expanded() {
        let dir = std::env::temp_dir().join(format!("import-guard-args-{}", std::process::id()));
        std::fs::write(&dir, "--crate-name\nfrom_file\nsrc/lib.rs\n").unwrap();
        let args = expand(&[format!("@{}", dir.display()), "--test".into()]).unwrap();
        std::fs::remove_file(&dir).unwrap();
        let inv = Invocation::parse(&args);
        assert_eq!(inv.crate_name.as_deref(), Some("from_file"));
        assert!(inv.test);
    }
}
