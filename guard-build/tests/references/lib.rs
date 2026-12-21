// How references are collected: modules as targets, method calls, macro tokens and
// serde attributes. Every module denies crate::store and ::std::fs so each reference
// gets a decision.
architecture! {
    for(**) { outgoing { deny(crate::store, ::std::fs, crate::codec); } }
}
mod store {
    pub struct Db;
    impl Db {
        pub fn get(&self) {}
        pub fn local(&self) { self.get(); }
    }
    pub mod cache { pub fn hot() {} }
    pub fn open() -> Db { Db }
}
mod codec {
    pub fn encode<S>(_: &u8, _: S) {}
    pub struct Wire;
}
mod modules {
    // A module itself is a definition: importing it references the module.
    use crate::store;
    use crate::store::cache::{self};
    fn f() { store::open(); cache::hot(); }
}
mod methods {
    // A method call resolves to the impl's module; calls within it are skipped.
    fn f(db: &crate::store::Db) { db.get(); }
}
mod tokens {
    use crate::store as st;
    fn f() {
        println!("{:?}", ::std::fs::read("."));
        println!("{:?}", self::g());
        println!("{:?}", super::store::open());
        println!("{:?}", super::super::beyond::x());
        println!("{:?}", st::open());
        println!("{:?}", Self::missing());
        dbg!(crate::store::cache::hot());
    }
    fn g() {}
    mod inner {
        fn h() { println!("{:?}", super::super::store::Db); }
    }
}
mod serde_attrs {
    #[serde(with = "crate::codec", from = "crate::codec::Wire", rename = "x")]
    #[serde(flatten, default = "crate::store::open", skip_serializing_if = 1)]
    #[serde(into = "Vec<crate::store::Db>", serialize_with = "not a path")]
    #[serde]
    struct S;
}
