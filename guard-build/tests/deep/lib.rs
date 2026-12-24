//! `incoming(deep)`: references that name a module below the owner instead of going
//! through the owner. The crate root holds the example of the specification; every other
//! module is one situation. The tests find lines by their `// @name` markers.
pub mod domain {
    architecture! {
        incoming(deep) {
            allow_only(crate::service, reason = "domain の型は crate::domain から import する");
        }
    }
    pub mod internal {
        pub struct User;
        impl User {
            pub fn new() -> Self {
                User
            }
            pub fn save(&self) {}
        }
    }
    pub use internal::User; // @own
    pub fn make() -> User {
        User
    }
}

pub mod ui {
    use crate::domain::User; // @facade
    pub fn through() {
        let _ = User::new(); // @imported
    }
    pub fn plain() {
        use crate::domain::internal::User; // @use
        let _: Option<User> = None; // @after-use
    }
    pub fn full() {
        let _ = crate::domain::internal::User::new(); // @expression
    }
    pub fn module() {
        use crate::domain::internal; // @module
    }
    pub fn glob() {
        use crate::domain::internal::*; // @glob
    }
    pub fn group() {
        use crate::domain::{internal::User}; // @group
    }
    pub fn alias() {
        use crate::domain::internal as i; // @alias
        let _: Option<i::User> = None; // @aliased
    }
    pub fn method() {
        crate::domain::make().save(); // @method
    }
    pub fn tokens() {
        let _ = vec![crate::domain::internal::User::new()]; // @tokens
    }
}

pub mod service {
    use crate::domain::internal::User; // @service
}

// Both `domain` and `domain::internal` declare it: the child's layer decides a path
// below the child first, and only the parent's sees a path that ends in the child.
pub mod nested {
    pub mod domain {
        architecture! { incoming(deep) { deny(crate::nested::ui); } }
        pub mod internal {
            architecture! { incoming(deep) { allow(crate::nested::ui); } }
            pub struct X;
            pub mod sub {
                pub struct Y;
            }
        }
    }
    pub mod ui {
        use crate::nested::domain::internal::sub::Y; // @below-child
        use crate::nested::domain::internal::X; // @in-child
    }
}

// An allow of the plain incoming does not lift a denial of incoming(deep).
pub mod beside_incoming {
    pub mod domain {
        architecture! {
            incoming { allow(crate::beside_incoming::ui); }
            incoming(deep) { default(deny); }
        }
        pub mod internal {
            pub struct User;
        }
    }
    pub mod ui {
        use crate::beside_incoming::domain::internal::User; // @beside
    }
}

// A deep reference needs the expect: fulfilled.
pub mod expected {
    pub mod domain {
        architecture! { incoming(deep) { expect(crate::expected::ui); default(deny); } }
        pub mod internal {
            pub struct User;
        }
        pub use internal::User;
    }
    pub mod ui {
        use crate::expected::domain::internal::User; // @expected
    }
}

// No deep reference: unfulfilled.
pub mod unexpected {
    pub mod domain {
        architecture! { incoming(deep) { expect(crate::unexpected::ui); default(deny); } }
        pub mod internal {
            pub struct User;
        }
        pub use internal::User;
    }
    pub mod ui {
        use crate::unexpected::domain::User; // @unexpected
    }
}

// Nothing is below a module without submodules: ineffective.
pub mod leaf {
    architecture! { incoming(deep) { default(deny); } }
    pub struct L;
}

// The same rule in two scopes. In a module without submodules only its deep half is
// ineffective.
pub mod mixed {
    pub mod domain {
        architecture! { incoming(deep, construct) { deny(crate::mixed::ui); } }
        pub mod internal {
            architecture! { incoming(deep, construct) { deny(crate::mixed::ui); } }
            pub struct P {
                pub x: u8,
            }
        }
        pub use internal::P;
    }
    pub mod ui {
        use crate::mixed::domain::P; // @mixed-facade
        pub fn f() {
            let _ = P { x: 1 }; // @mixed-construct
            let _: Option<crate::mixed::domain::internal::P> = None; // @mixed-deep
        }
    }
}

// The definition is outside `domain`, which re-exports it below itself: the rules of
// `domain` do not check the reference, whatever path it is written with.
pub mod foreign {
    pub mod other {
        pub struct Thing;
    }
    pub mod domain {
        architecture! { incoming(deep) { default(deny); } }
        pub mod internal {
            pub use crate::foreign::other::Thing;
        }
    }
    pub mod ui {
        use crate::foreign::domain::internal::Thing; // @foreign
    }
}

// How the named modules are read off the path as written.
pub mod spelling {
    pub mod domain {
        architecture! { incoming(deep) { default(deny); } }
        pub mod internal {
            pub struct User;
            pub struct Other;
            pub mod sub {
                pub struct Z;
            }
            #[macro_export]
            macro_rules! shout {
                () => {};
            }
            pub use shout;
            pub use crate::spelling::domain as back;
        }
        pub use internal::User;
        pub struct Top;
        // A module with the name of a macro the owner itself offers.
        pub mod whisper {}
        #[macro_export]
        macro_rules! murmur {
            () => {};
        }
        pub use murmur as whisper;
    }
    pub mod ui {
        use super::domain::internal::Other; // @super
        pub fn groups() {
            use crate::spelling::domain::{
                Top, // @group-top
                internal::{sub::Z, User as U}, // @group-nested
                self as d, // @group-self
            };
            let _: Option<d::internal::Other> = None; // @alias-prefix
            crate::spelling::domain::internal::shout!(); // @macro-call
            crate::spelling::domain::whisper!(); // @macro-beside-module
            let _: Option<crate::spelling::domain::internal::back::Top> = None; // @repeated
        }
    }
}

// A full path through the submodule whose last segment is defined outside the owner: a
// method of a trait of another module or of an external crate. The member is judged
// where it is defined, if anywhere, so the qualifier stands in for it.
pub mod trait_member {
    pub mod traits {
        pub trait Make {
            fn make() -> Self;
        }
    }
    pub mod domain {
        architecture! {
            incoming(deep) {
                allow(crate::trait_member::service);
                expect(crate::trait_member::legacy);
                default(deny);
            }
        }
        pub mod internal {
            pub struct User;
            impl User {
                pub fn new() -> Self {
                    User
                }
            }
            impl crate::trait_member::traits::Make for User {
                fn make() -> Self {
                    User
                }
            }
            impl Default for User {
                fn default() -> Self {
                    User
                }
            }
        }
        pub use internal::User;
    }
    pub mod ui {
        use crate::trait_member::traits::Make;
        pub fn f() {
            let _ = crate::trait_member::domain::internal::User::new(); // @inherent-member
            let _ = crate::trait_member::domain::internal::User::make(); // @trait-member
            let _ = crate::trait_member::domain::internal::User::default(); // @external-member
            let _ = crate::trait_member::domain::User::make(); // @facade-member
        }
    }
    pub mod service {
        use crate::trait_member::traits::Make;
        pub fn f() {
            let _ = crate::trait_member::domain::internal::User::make(); // @allowed-member
        }
    }
    pub mod legacy {
        pub fn f() {
            let _ = crate::trait_member::domain::internal::User::default(); // @expected-member
        }
    }
}

// The glob of a group is the glob of the path around the group.
pub mod group_glob {
    pub mod domain {
        architecture! { incoming(deep) { default(deny); } }
        pub mod internal {
            pub struct User;
            pub mod sub {
                pub struct Z;
            }
        }
    }
    pub mod ui {
        pub fn alone() {
            use crate::group_glob::domain::internal::{*}; // @glob-alone
        }
        pub fn beside() {
            use crate::group_glob::domain::{internal::{sub::Z, *}}; // @glob-beside
        }
        pub fn owner() {
            use crate::group_glob::domain::{*}; // @glob-owner
        }
        pub fn external() {
            use std::fs::{*}; // @glob-external
        }
    }
}
