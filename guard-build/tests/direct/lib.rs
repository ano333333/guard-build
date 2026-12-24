// `P` is a path and everything below it, `exact(P)` the path alone and `direct(P)` what
// the module `P` defines itself. Every user module below makes the same five references.
mod domain {
    pub struct User;
    impl User {
        pub fn new() -> Self {
            Self
        }
    }
    pub fn load() {}
    pub mod sub {
        pub fn f() {}
    }
}
mod empty {}

mod exact_module {
    architecture! { outgoing { deny(exact(crate::domain)); } }
    use crate::domain;
    fn user(_: crate::domain::User) {}
    fn run() {
        crate::domain::User::new();
        crate::domain::load();
        crate::domain::sub::f();
    }
}
mod direct_module {
    architecture! { outgoing { deny(direct(crate::domain)); } }
    use crate::domain;
    fn user(_: crate::domain::User) {}
    fn run() {
        crate::domain::User::new();
        crate::domain::load();
        crate::domain::sub::f();
    }
}
mod members {
    architecture! { outgoing { deny(crate::domain::User::*); } }
    use crate::domain;
    fn user(_: crate::domain::User) {}
    fn run() {
        crate::domain::User::new();
        crate::domain::load();
        crate::domain::sub::f();
    }
}
mod lifted {
    // direct(M) is narrower than M: the allow lifts the deny for the direct definitions.
    architecture! { outgoing { deny(crate::domain); allow(direct(crate::domain)); } }
    use crate::domain;
    fn user(_: crate::domain::User) {}
    fn run() {
        crate::domain::User::new();
        crate::domain::load();
        crate::domain::sub::f();
    }
}
mod narrowed {
    // A type of M with its members is narrower than direct(M): the deny wins.
    architecture! { outgoing { allow(direct(crate::domain)); deny(crate::domain::User); } }
    use crate::domain;
    fn user(_: crate::domain::User) {}
    fn run() {
        crate::domain::User::new();
        crate::domain::load();
        crate::domain::sub::f();
    }
}
mod apart {
    // direct(M) and a child module of M share nothing.
    architecture! { outgoing { allow(direct(crate::domain)); deny(crate::domain::sub); } }
    use crate::domain;
    fn user(_: crate::domain::User) {}
    fn run() {
        crate::domain::User::new();
        crate::domain::load();
        crate::domain::sub::f();
    }
}
mod globbed {
    // A glob or a group in direct(...) names several modules.
    architecture! { outgoing { deny(direct(crate::*::{sub, missing})); } }
    use crate::domain;
    fn user(_: crate::domain::User) {}
    fn run() {
        crate::domain::User::new();
        crate::domain::load();
        crate::domain::sub::f();
    }
}

mod parent {
    architecture! { outgoing { forbid(direct(crate::domain)); } }
    mod child {
        architecture! { outgoing { allow(crate::domain::sub, exact(crate::domain)); } }
        #[cfg(feature = "conflict")]
        architecture! { outgoing { allow(crate::domain::User); } }
    }
}
#[cfg(feature = "conflict")]
mod ambiguous {
    // Each matches something the other does not: crate::empty has no `sub`, and the
    // module crate::domain::sub is no direct definition.
    architecture! { outgoing { allow(direct(crate::**)); deny(crate::**::sub); } }
}

mod entry {
    // The last reference of a path decides, as for any deny_transitive target.
    architecture! { outgoing { deny_transitive(direct(crate::domain::sub)); } }
    fn run() {
        crate::hop::go();
    }
}
mod hop {
    pub fn go() {
        crate::domain::sub::f();
    }
}

mod lints {
    architecture! {
        outgoing {
            // No module matches: unknown_target.
            deny(direct(crate::missing));
            // A module that defines nothing is still a module.
            deny(direct(crate::empty));
            // Inside the owner's subtree: ineffective_rule.
            deny(direct(self));
            // Equivalent module patterns: redundant_rule.
            allow(direct(crate::domain::**));
            allow(direct(crate::domain::**::**));
            // Never the same target as direct(...), even where both match the same.
            allow(crate::hop::*);
            allow(direct(crate::hop));
        }
    }
    fn local() {}
}
