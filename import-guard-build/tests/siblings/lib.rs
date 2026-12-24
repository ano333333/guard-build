// Sibling modules that must not depend on each other, written with `for(*)` and
// `super::*` alone. The declaration is in features/mod.rs; README.md quotes it.
mod features;
mod shared {
    pub struct Clock;
    pub fn now() {}
}
