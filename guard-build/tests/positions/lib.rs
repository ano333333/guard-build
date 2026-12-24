// Rules are located at their operation names, not at the macro invocation: each rule of
// a multi-line declaration has its own line, and rules sharing a line differ by column.
mod ui {
    architecture! {
        outgoing {
            deny(crate::store);
            allow(::unused); deny(crate::clients); forbid(::std::fs);
        }
        incoming { deny(crate::store); }
    }
    use crate::store::Store;
    use crate::clients::Client;
    pub fn read() { let _ = std::fs::read("x"); }
}
// A rule of a for section has one location, whichever selected module it is applied to.
mod features {
    architecture! {
        for(*) {
            outgoing { deny(crate::store); }
            acyclic();
        }
    }
    mod one {
        use crate::store::Store;
    }
    mod two {
        // Two references on one line are two violations, told apart by their columns.
        fn load() -> crate::store::Store { crate::store::Store }
    }
}
mod graph {
    architecture! {
        acyclic();
        outgoing {
            deny_transitive(crate::clients);
        }
    }
    mod a { use super::b::B; pub struct A; }
    mod b { use super::a::A; pub struct B; fn f() { crate::store::open(); } }
}
mod store {
    pub struct Store;
    pub fn open() -> crate::clients::Client { crate::clients::Client }
    fn back() { let _ = crate::ui::read; }
}
mod clients {
    pub struct Client;
}
// A parse error is located at its token, here the unknown operation three lines below the
// macro path. It invalidates every declaration, so it is a variant of its own.
#[cfg(feature = "broken")]
mod broken {
    architecture! {
        outgoing { deny(crate::store); }
        incoming {
            deny(crate::ui); permit(crate::ui);
        }
    }
}
