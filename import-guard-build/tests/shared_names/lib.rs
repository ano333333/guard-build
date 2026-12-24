// Names that a macro shares with a module, a function or a re-export, aliases of enums,
// and a macro that another macro defines. Each reference has the kind of what it names.
#![feature(decl_macro)]
#[macro_use]
mod defs {
    architecture! {
        incoming(macro) { deny(crate::ui, crate::importer, crate::tokens); }
        incoming(fn) { deny(crate::tokens); }
        incoming(type) { deny(crate::ui); }
    }
    // A module and a macro in textual scope.
    pub mod m {}
    macro_rules! m {
        () => {};
    }
    // A function and a macro, re-exported under one name.
    pub fn f() {}
    macro_rules! f {
        () => {};
    }
    pub(crate) use f as ff;
    // A function and a macro with one path.
    pub fn dual() -> u8 {
        0
    }
    pub macro dual() {
        1
    }
    pub enum Status {
        Ready,
        Named { x: u8 },
    }
    pub type S = Status;
    // Defined by an expansion: only in textual scope and not in the syntax.
    macro_rules! make {
        ($n:ident) => {
            macro_rules! $n {
                () => {
                    1
                };
            }
        };
    }
    make!(generated);
}
mod ui {
    use crate::defs::m as module;
    fn run() {
        crate::defs::ff!();
        crate::defs::ff();
        let _ = crate::defs::S::Ready;
        let _ = crate::defs::S::Named { x: 1 };
        let _ = generated!();
    }
}
mod importer {
    pub use crate::defs::dual;
}
mod tokens {
    fn run() {
        let _ = vec![crate::defs::dual()];
        let _ = vec![crate::defs::dual!()];
    }
}
mod caller {
    architecture! { outgoing { deny(exact(crate::defs::generated)); } }
    fn run() {
        let _ = generated!();
    }
}
