mod x { pub fn f() {} }
mod first {
    architecture! { outgoing { allow(crate::x); deny(crate::x); } }
    use crate::x::f;
}
mod last {
    architecture! { outgoing { deny(crate::x); allow(crate::x); } }
    use crate::x::f;
}
mod unused {
    architecture! { outgoing { deny(crate::components::**); } }
    architecture! { outgoing { allow(crate::**::widget); } }
}
mod equivalent {
    architecture! { incoming { allow_only(crate::clients); deny(crate::clients::**); } }
}
