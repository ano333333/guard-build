// Every kind of definition `incoming(kind)` can name. `crate::ui` is denied each kind
// by a rule of its own, and makes one reference or more of each.
#![feature(decl_macro)]
mod defs {
    architecture! {
        incoming(trait) { deny(crate::ui); }
        incoming(inherent) { deny(crate::ui); }
        incoming(fn) { deny(crate::ui); }
        incoming(struct) { deny(crate::ui); }
        incoming(enum) { deny(crate::ui); }
        incoming(union) { deny(crate::ui); }
        incoming(type) { deny(crate::ui); }
        incoming(const) { deny(crate::ui); }
        incoming(static) { deny(crate::ui); }
        incoming(macro) { deny(crate::ui); }
    }
    pub struct User;
    impl User {
        pub const LIMIT: usize = 10;
        pub fn new() -> Self {
            Self
        }
    }
    pub enum Status {
        Ready,
    }
    pub union Bits {
        pub int: u32,
        pub float: f32,
    }
    pub type Id = User;
    pub const MAX: usize = 3;
    pub static COUNTER: usize = 0;
    pub fn free() {}
    pub trait Shape {
        const SIDES: usize;
        type Unit;
    }
    impl Shape for User {
        const SIDES: usize = 0;
        type Unit = ();
    }
    // Reached by path through the `use` below.
    macro_rules! m {
        () => {
            1
        };
    }
    pub(crate) use m;
    // Defined here, though `#[macro_export]` also names it `crate::exported`.
    #[macro_export]
    macro_rules! exported {
        () => {
            2
        };
    }
    pub macro modern() {
        3
    }
}
#[macro_use]
mod textual {
    architecture! { incoming(macro) { deny(crate::ui); } }
    // Only in textual scope: no path names it.
    macro_rules! legacy {
        () => {
            4
        };
    }
}
mod ui {
    use crate::defs::m;
    fn types(_: crate::defs::Id, _: crate::defs::User, _: crate::defs::Bits) {}
    fn values() {
        let _ = crate::defs::MAX;
        let _ = crate::defs::COUNTER;
        let _ = crate::defs::User::LIMIT;
        let _ = crate::defs::Status::Ready;
        let _ = <crate::defs::User as crate::defs::Shape>::SIDES;
        crate::defs::free();
    }
    fn alias() {
        let _ = crate::defs::Id::new();
    }
    fn macros() {
        let _ = crate::defs::m!();
        let _ = m!();
        let _ = crate::exported!();
        let _ = crate::defs::modern!();
        let _ = legacy!();
    }
}
mod caller {
    architecture! { outgoing { deny(exact(crate::defs::m), exact(crate::textual::legacy)); } }
    fn run() {
        let _ = crate::defs::m!();
        let _ = legacy!();
        let _ = crate::defs::modern!();
    }
}
