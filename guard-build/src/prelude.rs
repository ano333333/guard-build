//! Names the language and the edition 2024 prelude provide without an import. Only the
//! crate's own files are loaded, so these tables stand in for std when a path does not
//! resolve.
//!
//! The prelude is `std::prelude::rust_2024`: `std::prelude::v1` plus
//! `core::prelude::rust_2024` (`FromIterator`, `TryFrom`, `TryInto`, `Future`,
//! `IntoFuture`), as defined in std/src/prelude/{mod,v1}.rs and core/src/prelude/{mod,v1}.rs
//! of the toolchain's library source (rust-lib-src of Rust 1.99). Derive macros (`Debug`, `Hash`,
//! ...) and other macros are macro-namespace names and are not listed here. Each entry
//! is spelled with its public `std` module, which `core` and `alloc` share.

/// The crate a prelude name is defined in, which decides its path under `#![no_std]`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Core,
    Alloc,
}

use Origin::{Alloc, Core};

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
        match (self.no_std, origin) {
            (false, _) => Some(format!("::std::{path}")),
            (true, Core) => Some(format!("::core::{path}")),
            (true, Alloc) => None,
        }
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
}
