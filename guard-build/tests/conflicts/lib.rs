mod x { pub fn f() {} }
mod first {
    architecture! { outgoing { allow(crate::x); deny(crate::x); } }
    use crate::x::f;
}
mod last {
    architecture! { outgoing { deny(crate::x); allow(crate::x); } }
    use crate::x::f;
}
