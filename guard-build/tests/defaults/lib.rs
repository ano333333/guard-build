mod a { pub struct A; }
mod b { pub struct B; }
mod c { pub struct C; }
mod open {
    architecture! { outgoing {
        default(local, deny);
        default(external, allow);
        allow(crate::a);
        deny(::std::fs);
    } }
    use crate::a::A;
    use crate::b::B;
    use std::fs::read;
    use tokio::task;
}
// Separate allow_only declarations add up instead of intersecting.
mod either {
    architecture! { outgoing { allow_only(crate::a); } }
    architecture! { outgoing { allow_only(crate::b); } }
    use crate::a::A;
    use crate::b::B;
    use crate::c::C;
    use std::fs::read;
}
mod mixed {
    architecture! { outgoing { allow(crate::b); allow_only(crate::a); } }
    use crate::a::A;
    use crate::b::B;
    use crate::c::C;
}
mod parent {
    architecture! {
        outgoing { default(deny); }
        for(child) { outgoing { allow_only(crate::a); } }
    }
    pub mod child {
        architecture! { outgoing { allow(crate::b); allow(::std); } }
        use crate::a::A;
        use crate::b::B;
        use crate::c::C;
        use std::fmt;
        use tokio::task;
    }
    pub mod free {
        architecture! { outgoing { default(allow); default(local, allow); } }
        use crate::c::C;
        use tokio::task;
    }
    use crate::a::A;
}
mod guarded {
    architecture! {
        incoming { default(deny); allow(crate::user); }
        incoming(struct) { default(allow); deny(crate::user::nested); }
    }
    pub struct G;
    pub fn f() {}
}
mod user {
    use crate::guarded::G;
    pub mod nested { use crate::guarded::G; }
}
mod stranger { use crate::guarded::f; }
// Empty outgoing allow_only() denies local and external paths, like default(deny).
mod sealed {
    architecture! { outgoing { allow_only(); allow(crate::a, ::std::fmt); } }
    use crate::a::A;
    use crate::b::B;
    use std::fmt;
    use std::fs::read;
}
// Empty incoming allow_only() covers the using modules, which are always local.
mod closed {
    architecture! { incoming { allow_only(); } }
    pub struct Z;
}

#[cfg(feature = "conflict")]
mod conflicting {
    architecture! { outgoing { allow_only(crate::a); } }
    architecture! { outgoing { default(local, allow); } }
    architecture! {
        incoming(struct, enum) { default(deny); }
        incoming(enum) { default(local, allow); }
    }
}
#[cfg(feature = "conflict")]
mod emptied {
    architecture! { outgoing { allow_only(); default(external, allow); } }
}
#[cfg(feature = "conflict")]
mod selected {
    architecture! { for(inner) { outgoing { default(external, deny); } } }
    pub mod inner {
        architecture! { outgoing { default(allow); } }
    }
}
