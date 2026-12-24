mod domain {
    architecture! {
        incoming(implement) { allow_only(crate::adapters); }
        incoming(construct) { allow_only(crate::factory); }
    }
    pub trait Repository { fn get(&self); }
    pub unsafe trait Risky {}
    pub trait Convert<T> {}
    pub struct User { pub id: u32 }
    impl User {
        pub fn new() -> Self { Self { id: 0 } }
    }
    pub struct Id(pub u32);
    pub struct Marker;
    pub union Bits { pub a: u32, pub b: f32 }
    pub enum Status { Ready, Code(u32), Failed { code: u32 } }
    pub type Alias = User;
}
mod adapters {
    use crate::domain::Repository;
    pub struct Db;
    impl Repository for Db { fn get(&self) {} }
}
mod service {
    use crate::domain::{Convert, Repository, Risky};
    pub struct Mine;
    pub struct Other;
    impl Repository for Mine { fn get(&self) {} }
    unsafe impl Risky for Mine {}
    impl<T> Convert<T> for Mine {}
    impl !Repository for Other {}
    impl std::fmt::Debug for Mine {}
    // None of these implements the trait.
    fn process<T: Repository>(repo: &T, _: &dyn Repository, _: impl Repository) { repo.get(); }
    trait Sub: Repository {}
    impl Mine { fn own(&self) {} }
    #[derive(Clone)]
    struct Derived;
    macro_rules! implement {
        ($ty:ty) => { impl crate::domain::Repository for $ty { fn get(&self) {} } };
    }
    implement!(Derived);
}
mod factory {
    use crate::domain::{Status, User};
    fn user() -> User { User { id: 1 } }
    fn status() -> Status { Status::Ready }
}
mod app {
    use crate::domain::{Alias, Bits, Id, Marker, Status, User};
    fn build(base: User) {
        let _ = User { id: 1 };
        let _ = User { ..base };
        let _ = Id(1);
        let _ = Marker;
        let _ = [1].map(Id);
        let _ = Bits { a: 1 };
        let _ = Status::Ready;
        let _ = Status::Code(1);
        let _ = Status::Failed { code: 1 };
        let _ = [1].map(Status::Code);
    }
    // None of these makes a value directly.
    fn read(user: User, status: Status, number: Id, marker: Marker) -> u32 {
        let User { id } = user;
        let Id(inner) = number;
        let Marker = marker;
        let _ = match status {
            Status::Ready => 0,
            Status::Code(code) => code,
            Status::Failed { code } => code,
        };
        let _: Option<User> = None;
        let _ = User::new();
        let _ = vec![User { id: 2 }];
        let _ = Alias { id: 3 };
        id + inner
    }
}
mod extension {
    impl crate::domain::User {
        fn make() -> Self { Self { id: 0 } }
        fn same(&self) -> Self { Self::new() }
    }
    impl crate::domain::Id {
        fn zero() -> Self { Self(0) }
        fn wrap(values: [u32; 1]) -> [Self; 1] { values.map(Self) }
        fn unwrap(self) -> u32 { let Self(inner) = self; inner }
    }
    impl crate::domain::Marker {
        fn make() -> Self { Self }
    }
    impl crate::domain::Status {
        fn ready() -> Self { Self::Ready }
        fn failed() -> Self { Self::Failed { code: 1 } }
    }
    impl Default for crate::domain::Bits {
        fn default() -> Self { Self { a: 0 } }
    }
}
// A reference with a usage needs the permission of its kind too.
mod contract {
    architecture! {
        incoming(trait) { allow_only(crate::consumer); }
        incoming(implement) { allow_only(crate::provider); }
    }
    pub trait Port {}
}
mod provider {
    struct Wire;
    impl crate::contract::Port for Wire {}
}
mod consumer {
    struct Fake;
    fn take<T: crate::contract::Port>() {}
    impl crate::contract::Port for Fake {}
}
// The same rule for a kind and a usage.
mod shared {
    architecture! { incoming(trait, implement) { deny(crate::intruder); } }
    pub trait Hook {}
}
mod intruder {
    struct Mine;
    impl crate::shared::Hook for Mine {}
}
mod model {
    pub struct Point { pub x: u32 }
    pub struct Unit;
    pub trait Shape {}
}
mod ui {
    architecture! {
        outgoing(construct) { deny(crate::model); }
        outgoing(implement) { deny(crate::model, ::std::fmt); }
    }
    struct View;
    fn draw(point: &crate::model::Point) -> crate::model::Point {
        let _ = crate::model::Unit;
        crate::model::Point { x: point.x }
    }
    fn bound<T: crate::model::Shape>() {}
    impl crate::model::Shape for View {}
    impl std::fmt::Debug for View {}
    mod inner {
        architecture! { outgoing(construct) { allow(crate::model::Unit); } }
        fn make() {
            let _ = crate::model::Unit;
            let _ = crate::model::Point { x: 0 };
        }
    }
}
mod plain {
    architecture! { incoming(construct) { allow(crate::idle); } }
    pub struct Record;
}
mod idle {
    fn keep(_: crate::plain::Record) {}
}
// A variant named through an alias is still the variant.
mod aliased {
    type State = crate::domain::Status;
    fn make() -> State {
        let _ = State::Ready;
        State::Failed { code: 2 }
    }
}
// The left side of a destructuring assignment takes a value apart and makes none.
mod assigned {
    use crate::domain::{Id, User};
    fn read(user: User, number: Id, pair: (Id, u32)) -> u32 {
        let (a, b, c, d);
        User { id: a } = user;
        Id(b) = number;
        (Id(c), _) = pair;
        d = Id(a);
        a + b + c + d.0
    }
    impl crate::domain::Id {
        fn take(self) -> u32 { let inner; Self(inner) = self; inner }
    }
}
// An enum without variants is still open to construction.
mod never {
    architecture! { incoming(construct) { deny(crate::idle); } }
    pub enum Never {}
}
