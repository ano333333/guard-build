// Target comparisons with `direct(M)` count every item a reference can name in M: a
// macro, an inherent item whose `impl` is written in a block, and a path that reaches an
// item through a re-export. Each user below denies the direct definitions of a module
// and allows one such item, which is narrower.
mod macros {
    macro_rules! mac {
        () => {
            1
        };
    }
    pub(crate) use mac;
    pub fn other() {}
}
mod domain {
    pub struct User;
    const _: () = {
        impl User {
            pub const NAME: &'static str = "user";
            pub fn hidden() {}
        }
    };
    pub fn other() {}
}
mod facade {
    pub use crate::domain::User;
    pub fn other() {}
}

mod by_macro {
    architecture! { outgoing { deny(direct(crate::macros)); allow(crate::macros::mac); } }
    fn run() {
        let _ = crate::macros::mac!();
        crate::macros::other();
    }
}
mod by_block {
    architecture! { outgoing { deny(direct(crate::domain)); allow(crate::domain::User::hidden); } }
    fn run() {
        crate::domain::User::hidden();
        crate::domain::other();
    }
}
mod by_reexport {
    // A path in macro tokens is matched as written, so it names an item of the facade.
    architecture! { outgoing { deny(direct(crate::facade)); allow(crate::facade::User::NAME); } }
    fn run() {
        let _ = stringify!(crate::facade::User::NAME);
        crate::facade::other();
    }
}

#[cfg(feature = "conflict")]
mod parent {
    architecture! {
        outgoing { forbid(direct(crate::macros), direct(crate::domain), direct(crate::facade)); }
    }
    mod macro_child {
        architecture! { outgoing { allow(crate::macros::mac); } }
    }
    mod block_child {
        architecture! { outgoing { allow(crate::domain::User::hidden); } }
    }
    mod reexport_child {
        architecture! { outgoing { allow(crate::facade::User::NAME); } }
    }
}
