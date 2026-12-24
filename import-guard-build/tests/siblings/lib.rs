// Sibling modules that must not depend on each other, written with `for(*)` and
// `super::*` alone. The declaration is in features/mod.rs; the READMEs and docs/for.md quote it.
mod features;
mod shared {
    pub struct Clock;
    pub fn now() {}
}
