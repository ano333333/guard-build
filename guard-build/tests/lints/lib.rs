use import_guard::architecture as arch;
arch! {
    outgoing { deny(crate::domain, ::std::fs); }
    incoming { allow_only(crate::ui); }
    outgoing { allow_only(::std); default(local, deny); default(external, deny); allow_only(); }
    for(missing) { outgoing { deny(::std); } }
}
mod domain {
    use import_guard::{architecture as guard, other};
    guard! {
        outgoing { deny(crate::typo); }
        outgoing { deny(self::inner, ::std::env); }
        incoming { deny(crate::domain::User); }
        incoming { deny(::std); }
        incoming(fn) { allow_only(::std); }
        outgoing { allow_only(crate::ui, ::std); }
        outgoing { allow_only(crate::app, ::std); }
        outgoing { deny(exact(crate::app::Missing::new)); }
        outgoing { deny(crate::extra); }
        incoming(struct, enum) { deny(crate::ui, crate::app); }
        incoming(enum, struct) { deny(crate::app::**, crate::ui); }
    }
    pub struct User;
    pub mod inner {}
    other! { outgoing { deny(crate::nowhere); } }
}
mod ui {
    // The rename lives in domain, so guard! here is some other macro.
    guard! { outgoing { deny(crate::elsewhere); } }
    mod leaf {
        architecture! { acyclic(); }
    }
}
mod app {
    use foreign::architecture as arch;
    arch! { outgoing { deny(crate::unrelated); } }
}
#[cfg(feature = "extra")]
mod extra {}
