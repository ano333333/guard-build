//! Names the language and the edition 2024 prelude provide without an import. Only the
//! crate's own files are loaded, so these tables stand in for std when a path does not
//! resolve.
//!
//! The prelude is `std::prelude::rust_2024`: `std::prelude::v1` plus
//! `core::prelude::rust_2024` (`FromIterator`, `TryFrom`, `TryInto`, `Future`,
//! `IntoFuture`), as defined in std/src/prelude/{mod,v1}.rs and
//! core/src/prelude/{mod,v1}.rs of the toolchain's library source (rust-lib-src of
//! Rust 1.99). Derive macros (`Debug`, `Hash`, ...) are macro-namespace names and are
//! not listed. Each entry is spelled with its public `std` module, which `core` and
//! `alloc` share.
//!
//! The bang macros are those std exports at its root (`#[macro_export]` in std and the
//! `pub use core::{...}` and `alloc_crate::{format, vec}` re-exports in std/src/lib.rs),
//! all of which the prelude also provides.

/// The crate a prelude name is defined in, which decides its path under `#![no_std]`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Core,
    Alloc,
    Std,
}

use crate::model::Match;
use Origin::{Alloc, Core, Std};

/// Name, path below the crate root and defining crate.
const PRELUDE: &[(&str, &str, Origin)] = &[
    // std::prelude::v1 and core::prelude::v1
    ("Send", "marker::Send", Core),
    ("Sized", "marker::Sized", Core),
    ("Sync", "marker::Sync", Core),
    ("Unpin", "marker::Unpin", Core),
    ("Copy", "marker::Copy", Core),
    ("Drop", "ops::Drop", Core),
    ("Fn", "ops::Fn", Core),
    ("FnMut", "ops::FnMut", Core),
    ("FnOnce", "ops::FnOnce", Core),
    ("AsyncFn", "ops::AsyncFn", Core),
    ("AsyncFnMut", "ops::AsyncFnMut", Core),
    ("AsyncFnOnce", "ops::AsyncFnOnce", Core),
    ("drop", "mem::drop", Core),
    ("align_of", "mem::align_of", Core),
    ("align_of_val", "mem::align_of_val", Core),
    ("size_of", "mem::size_of", Core),
    ("size_of_val", "mem::size_of_val", Core),
    ("Clone", "clone::Clone", Core),
    ("Eq", "cmp::Eq", Core),
    ("Ord", "cmp::Ord", Core),
    ("PartialEq", "cmp::PartialEq", Core),
    ("PartialOrd", "cmp::PartialOrd", Core),
    ("AsMut", "convert::AsMut", Core),
    ("AsRef", "convert::AsRef", Core),
    ("From", "convert::From", Core),
    ("Into", "convert::Into", Core),
    ("Default", "default::Default", Core),
    ("DoubleEndedIterator", "iter::DoubleEndedIterator", Core),
    ("ExactSizeIterator", "iter::ExactSizeIterator", Core),
    ("Extend", "iter::Extend", Core),
    ("IntoIterator", "iter::IntoIterator", Core),
    ("Iterator", "iter::Iterator", Core),
    ("Option", "option::Option", Core),
    ("Some", "option::Option::Some", Core),
    ("None", "option::Option::None", Core),
    ("Result", "result::Result", Core),
    ("Ok", "result::Result::Ok", Core),
    ("Err", "result::Result::Err", Core),
    // std::prelude::v1 only
    ("ToOwned", "borrow::ToOwned", Alloc),
    ("Box", "boxed::Box", Alloc),
    ("String", "string::String", Alloc),
    ("ToString", "string::ToString", Alloc),
    ("Vec", "vec::Vec", Alloc),
    // core::prelude::rust_2021 and rust_2024
    ("FromIterator", "iter::FromIterator", Core),
    ("TryFrom", "convert::TryFrom", Core),
    ("TryInto", "convert::TryInto", Core),
    ("Future", "future::Future", Core),
    ("IntoFuture", "future::IntoFuture", Core),
];

/// Bang macros at the root of std, with the crate defining them.
const MACROS: &[(&str, Origin)] = &[
    ("assert", Core),
    ("assert_eq", Core),
    ("assert_ne", Core),
    ("assert_matches", Core),
    ("debug_assert", Core),
    ("debug_assert_eq", Core),
    ("debug_assert_ne", Core),
    ("debug_assert_matches", Core),
    ("cfg", Core),
    ("cfg_select", Core),
    ("column", Core),
    ("compile_error", Core),
    ("concat", Core),
    ("env", Core),
    ("file", Core),
    ("format_args", Core),
    ("include", Core),
    ("include_bytes", Core),
    ("include_str", Core),
    ("line", Core),
    ("matches", Core),
    ("module_path", Core),
    ("option_env", Core),
    ("panic", Core),
    ("stringify", Core),
    ("todo", Core),
    ("unimplemented", Core),
    ("unreachable", Core),
    ("write", Core),
    ("writeln", Core),
    ("format", Alloc),
    ("vec", Alloc),
    ("dbg", Std),
    ("eprint", Std),
    ("eprintln", Std),
    ("print", Std),
    ("println", Std),
    ("thread_local", Std),
    ("is_x86_feature_detected", Std),
    // Unstable
    ("concat_bytes", Core),
    ("const_format_args", Core),
    ("format_args_nl", Core),
    ("log_syntax", Core),
    ("trace_macros", Core),
    ("hash_map", Std),
];

/// Macros that share their name with a module of std or core (`std::vec`).
const MODULES: &[&str] = &["env", "panic", "vec"];

/// Primitive types, which a path may start with (`u16::MAX`, `str::len`).
const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64",
    "i128", "isize", "f16", "f32", "f64", "f128",
];

/// Whether the name is a primitive type, never an external reference.
pub(crate) fn primitive(name: &str) -> bool {
    PRIMITIVES.contains(&name)
}

/// Whether a token is a prelude type, trait or variant, as opposed to a function.
pub(crate) fn capitalized(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase()) && PRELUDE.iter().any(|(n, _, _)| *n == name)
}

/// The prelude of the analyzed crate: `std`'s, or `core`'s under `#![no_std]`.
#[derive(Clone, Copy, Default)]
pub(crate) struct Prelude {
    pub no_std: bool,
}

impl Prelude {
    /// The canonical path of a prelude name, such as `::std::vec::Vec` for `Vec`.
    pub(crate) fn item(self, name: &str) -> Option<String> {
        let (_, path, origin) = PRELUDE.iter().find(|(n, _, _)| *n == name)?;
        self.root(*origin).map(|root| format!("{root}::{path}"))
    }

    /// The canonical path of a std macro, such as `::std::println` for `println!`.
    pub(crate) fn macro_path(self, name: &str) -> Option<String> {
        let (_, origin) = MACROS.iter().find(|(n, _)| *n == name)?;
        self.root(*origin).map(|root| format!("{root}::{name}"))
    }

    fn root(self, origin: Origin) -> Option<&'static str> {
        match (self.no_std, origin) {
            (false, _) => Some("::std"),
            (true, Core) => Some("::core"),
            (true, Alloc | Std) => None,
        }
    }

    /// The target a rule means by `::name` for a std macro, as the macro was reported
    /// before std macros had their std paths. Only the bare `::name` is an alias: a std
    /// macro has no children, so `::name::rest` names a crate. Where the macro shares its
    /// name with a std module, the alias is exact so it does not cover the module.
    pub(crate) fn macro_alias(self, path: &str, mode: Match) -> Option<(String, Match)> {
        let name = path.strip_prefix("::")?;
        let canonical = self.macro_path(name)?;
        let mode = if MODULES.contains(&name) {
            Match::Exact
        } else {
            mode
        };
        Some((canonical, mode))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prelude_names_map_to_public_paths() {
        let std = Prelude::default();
        assert_eq!(std.item("Vec").as_deref(), Some("::std::vec::Vec"));
        assert_eq!(
            std.item("Some").as_deref(),
            Some("::std::option::Option::Some")
        );
        assert_eq!(std.item("Debug"), None);
        let core = Prelude { no_std: true };
        assert_eq!(core.item("Into").as_deref(), Some("::core::convert::Into"));
        assert_eq!(core.item("String"), None);
        assert!(primitive("usize") && !primitive("Usize"));
        assert!(capitalized("None") && !capitalized("drop"));
    }

    #[test]
    fn std_macros_and_their_rule_aliases() {
        let std = Prelude::default();
        let core = Prelude { no_std: true };
        assert_eq!(std.macro_path("println").as_deref(), Some("::std::println"));
        assert_eq!(core.macro_path("assert").as_deref(), Some("::core::assert"));
        assert_eq!(core.macro_path("println"), None);
        assert_eq!(std.macro_path("info"), None);
        assert_eq!(
            std.macro_alias("::println", Match::Subtree),
            Some(("::std::println".into(), Match::Subtree))
        );
        assert_eq!(
            std.macro_alias("::vec", Match::Subtree),
            Some(("::std::vec".into(), Match::Exact))
        );
        assert_eq!(
            std.macro_alias("::matches::assert_matches", Match::Subtree),
            None
        );
        assert_eq!(std.macro_alias("crate::println", Match::Subtree), None);
        assert_eq!(core.macro_alias("::println", Match::Subtree), None);
    }
}
