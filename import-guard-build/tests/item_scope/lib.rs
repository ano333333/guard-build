mod domain {
    architecture! {
        incoming { allow(crate::ui); }
        incoming(item = self::User::new) {
            allow_only(crate::factory, reason = "User の生成は factory に集約する");
        }
        incoming(item = self::User::delete) {
            allow_only(crate::usecases::delete_user);
        }
    }
    pub struct User { pub id: u32 }
    impl User {
        pub fn new() -> Self { Self { id: 0 } }
        pub fn delete(&self) {}
        pub fn name(&self) {}
    }
    // Inside the declaring subtree: never checked by the ranges above.
    pub mod inner {
        fn make() { super::User::new().delete(); }
    }
}
mod factory {
    use crate::domain::User;
    pub fn make() -> User { User::new() }
    fn drop(user: &User) { user.delete(); }
}
mod usecases {
    pub mod delete_user {
        fn run(user: &crate::domain::User) { user.delete(); user.name(); }
    }
    pub mod rename_user {
        fn run(user: &crate::domain::User) { user.delete(); user.name(); }
    }
}
mod ui {
    use crate::domain::User;
    fn show() -> User { let user = User::new(); user.name(); user }
    fn tree() { let _ = crate::tree::user::User::new(); }
    fn ids() { let _ = (crate::ids::a::Id, crate::ids::b::Id, crate::ids::c::Other); }
    fn grouped() { let g = crate::grouped::User::new(); g.delete(); g.name(); }
    fn shapes(_: crate::shapes::Thing) {
        let _ = crate::shapes::Thing::make();
        crate::shapes::internal::helper();
        let _ = crate::shapes::internal::deep::Deep;
        crate::shapes::free();
    }
}
// A parent and a child with the same range: the child's rules decide first.
mod tree {
    architecture! {
        incoming(item = self::user::User::new) { deny(crate::ui, crate::app); }
    }
    pub mod user {
        architecture! {
            incoming(item = self::User::new) { allow(crate::ui); deny(crate::tree::sibling); }
        }
        pub struct User;
        impl User { pub fn new() -> Self { User } }
    }
    // Inside `tree`, outside `tree::user`: only the child's rules apply.
    pub mod sibling {
        fn make() { let _ = super::user::User::new(); }
    }
}
mod app {
    fn tree() { let _ = crate::tree::user::User::new(); }
    fn shapes() { crate::shapes::free(); crate::shapes::internal::helper(); }
}
// One section per selected module, each with its own range. `c` has no `Id`.
mod ids {
    architecture! {
        for(*) {
            incoming(item = self::Id) { deny(crate::ui); }
        }
    }
    pub mod a { pub struct Id; }
    pub mod b { pub struct Id; }
    pub mod c { pub struct Other; }
}
mod grouped {
    architecture! {
        incoming(item = self::User::{new, delete}) { allow_only(crate::factory); }
    }
    pub struct User;
    impl User {
        pub fn new() -> Self { User }
        pub fn delete(&self) {}
        pub fn name(&self) {}
    }
}
mod shapes {
    architecture! {
        incoming(item = exact(self::Thing)) { deny(crate::ui); }
        incoming(item = self::internal) { deny(crate::ui); }
        incoming(item = direct(self)) { deny(crate::app); }
        incoming(item = self::Missing::neww) {}
    }
    pub struct Thing;
    impl Thing { pub fn make() -> Self { Thing } }
    pub fn free() {}
    pub mod internal {
        pub fn helper() {}
        pub mod deep { pub struct Deep; }
    }
}
// A raw identifier in a range names the module without `r#`.
mod r#type {
    architecture! {
        incoming(item = crate::r#type::User) { deny(crate::raw); }
    }
    pub struct User;
}
mod raw {
    fn f(_: crate::r#type::User) {}
}
