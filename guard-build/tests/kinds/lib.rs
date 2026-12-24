mod domain {
    architecture! {
        incoming(inherent) { allow_only(crate::service); }
        incoming(fn) { deny(crate::ui); }
        incoming(struct, enum) { deny(crate::adapter); }
        incoming(trait) { deny(crate::ui); }
    }
    pub struct User;
    impl User {
        pub fn new() -> Self { Self }
        pub fn save(&self) {}
        pub const LIMIT: usize = 10;
    }
    pub enum Status { Ready }
    pub trait Repository { fn get(&self); }
    impl Repository for User { fn get(&self) {} }
    pub fn load() -> User { User }
}
mod api { pub use crate::domain::{User as Account, Repository as Repo}; }
mod service {
    use crate::domain::{User, Repository};
    fn run() { let u=User::new(); u.save(); u.get(); }
}
mod ui {
    use crate::api::{Account, Repo};
    fn render(u: &Account) {
        let _ = Account::new();
        u.save();
        let _ = Account::LIMIT;
        crate::domain::load();
        u.get();
    }
    fn bound<T: crate::domain::Repository>() {}
}
mod adapter {
    pub use crate::api::Account;
    fn direct() { crate::domain::User::new(); }
    use crate::domain::Status::Ready;
    fn read<R: crate::domain::Repository>(repo:&R){ repo.get(); }
}
mod gated {
    architecture! {
        incoming { deny(crate::blocked); }
        incoming(fn) { allow(crate::blocked); }
    }
    pub fn run() {}
}
mod blocked { use crate::gated::run; }
mod contracts {
    architecture! {
        for(*) { incoming(trait) { allow_only(crate::adapter); } }
    }
    pub mod ports { pub trait Save {} }
}
impl crate::contracts::ports::Save for crate::domain::User {}
mod embedded {
    architecture! { incoming(fn, inherent) { allow_only(crate::adapter); } }
    pub fn default_id() -> usize { 0 }
    pub struct Id;
    impl Id { pub fn new() -> Self { Self } }
}
mod caller {
    struct Data { #[serde(default = "crate::embedded::default_id")] id: usize }
    fn call() { dbg!(crate::embedded::Id::new()); }
}
