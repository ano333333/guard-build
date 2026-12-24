import_guard::architecture! {
    for(*) {
        outgoing {
            deny(super::*, reason = "feature 同士は直接依存しない。共有するものは shared に置く");
        }
    }
}
// The variant `registry` adds the exception for what `features` defines itself.
#[cfg(feature = "registry")]
import_guard::architecture! {
    for(*) {
        outgoing {
            allow(direct(super));
        }
    }
}

pub struct Registry;
impl Registry {
    pub fn new() -> Self {
        Self
    }
}

pub mod auth {
    use crate::features::billing::Invoice; // @sibling
    use crate::shared::Clock; // @shared
    use super::Registry; // @registry
    pub struct Session;
    pub mod a {
        pub fn run() {
            super::b::help(); // @inside
            super::Session; // @parent
        }
    }
    pub mod b {
        pub fn help() {
            crate::features::profile::load(); // @nested
        }
    }
}
pub mod billing {
    pub struct Invoice;
    pub fn total(_: super::auth::Session) { // @back
        crate::shared::now(); // @shared_fn
        crate::features::Registry::new(); // @member
    }
}
pub mod profile {
    use crate::features; // @module
    pub fn load() {}
}
