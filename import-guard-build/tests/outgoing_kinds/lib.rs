mod domain {
    pub struct User;
    impl User {
        pub fn new() -> Self { Self }
        pub fn save(&self) {}
    }
    pub trait Repository { fn get(&self); }
    pub fn load() -> User { User }
    pub fn store() {}
}
mod ui {
    architecture! {
        outgoing(inherent, fn) {
            deny(crate::domain, reason = "ドメインロジックは UseCase 経由で実行する");
        }
    }
    use crate::domain::{Repository, User};
    fn show<R: Repository>(_: &User, _: &R) {}
    fn run(user: &User) {
        let _ = User::new();
        user.save();
        crate::domain::load();
    }
}
mod both {
    architecture! {
        outgoing { allow(crate::domain); }
        outgoing(fn) { deny(crate::domain); }
    }
    fn run(_: crate::domain::User) { crate::domain::load(); }
}
mod parent {
    architecture! { outgoing(fn) { deny(crate::domain); } }
    fn run() { crate::domain::load(); }
    mod child {
        architecture! { outgoing(fn) { allow(crate::domain::load); } }
        fn run() { crate::domain::load(); crate::domain::store(); }
    }
    mod plain {
        architecture! { outgoing { allow(crate::domain::load); } }
        fn run() { crate::domain::load(); }
    }
}
mod qualifier {
    architecture! { outgoing(struct) { deny(crate::domain); } }
    fn run() { let _ = crate::domain::User::new(); }
}
mod external {
    architecture! {
        outgoing(fn) {
            deny(::std::fs);
            allow_only(::std);
            forbid(crate::domain::store);
        }
    }
    fn run() { let _ = std::fs::read("x"); crate::domain::load(); crate::domain::store(); }
}
mod closed {
    architecture! { outgoing(fn, struct) { default(deny); allow(direct(crate::open)); } }
    fn run(_: crate::domain::User) {
        let _ = std::fs::read("x");
        crate::domain::load();
        crate::open::free();
        crate::open::inner::deep();
    }
    fn bound<R: crate::domain::Repository>() {}
}
mod sealed {
    architecture! { outgoing(fn) { allow_only(); } }
    fn run() { let _ = std::fs::read("x"); crate::domain::load(); }
}
mod open {
    pub fn free() {}
    pub mod inner { pub fn deep() {} }
}
mod pinned {
    architecture! { outgoing(fn) { forbid(crate::domain::load); } }
    mod lower {
        #[cfg(feature = "conflict")]
        architecture! { outgoing(fn) { allow(crate::domain::load); } }
        #[cfg(not(feature = "conflict"))]
        architecture! { outgoing { allow(crate::domain::load); } }
        fn run() { crate::domain::load(); }
    }
}
