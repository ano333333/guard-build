//! `expect(...)`: an exception that must be needed. Each module is one situation.
pub mod legacy {
    pub struct Session;
    pub struct Old;
    pub trait Plugin {}
    pub mod x {
        pub struct X;
    }
}
pub mod a {
    pub struct A;
    pub mod b {
        pub struct B;
    }
}

// The parent denies, the child expects, a reference exists: fulfilled.
pub mod parent_denies {
    architecture! { outgoing { deny(crate::legacy); } }
    pub mod child {
        architecture! {
            outgoing { expect(crate::legacy, reason = "until issue 123 is done"); }
        }
        use crate::legacy::Session;
        use crate::legacy::Old;
    }
}

// allow_only denies the rest by default, so the expect is needed: fulfilled.
pub mod beside_allow_only {
    architecture! { outgoing { allow_only(crate::a); expect(crate::legacy); } }
    use crate::a::A;
    use crate::legacy::Session;
}

// Nothing denies the reference: unfulfilled.
pub mod nothing_denies {
    architecture! {
        outgoing { expect(crate::legacy, reason = "nothing forbids this"); }
    }
    use crate::legacy::Session;
}

// The deny is there, but no reference to the excepted path: unfulfilled.
pub mod no_reference {
    architecture! { outgoing { deny(crate::legacy); expect(crate::legacy::x); } }
}

// An allow of the same layer permits the reference anyway: unfulfilled.
pub mod beside_allow {
    architecture! { outgoing { deny(crate::legacy); } }
    pub mod child {
        architecture! { outgoing { allow(crate::legacy); expect(crate::legacy); } }
        use crate::legacy::Session;
    }
}

// The child's allow decides and the parent is never asked: the parent's is unfulfilled.
pub mod child_allows {
    architecture! { outgoing { expect(crate::legacy); } }
    pub mod child {
        architecture! { outgoing { allow(crate::legacy); } }
        use crate::legacy::Session;
    }
}

// Two expects of one layer cover the same reference: both fulfilled.
pub mod twins {
    architecture! {
        outgoing {
            deny(crate::legacy);
            expect(crate::legacy::x);
            expect(crate::legacy::x::X);
        }
    }
    use crate::legacy::x::X;
}

// The incoming side: only the expected user may come in.
pub mod guarded {
    architecture! { incoming { default(deny); expect(crate::legacy_ui); } }
    pub struct Guard;
}
pub mod legacy_ui {
    use crate::guarded::Guard;
}

// Sections with a kind, a usage and an item range take expect as well.
pub mod scoped {
    architecture! {
        outgoing(struct) { deny(crate::legacy); expect(crate::legacy::Old); }
        outgoing(implement) { deny(crate::legacy); expect(crate::legacy::Plugin); }
        outgoing(trait) { expect(crate::legacy::Plugin); }
    }
    use crate::legacy::Old;
    pub struct Mine;
    impl crate::legacy::Plugin for Mine {}
}
pub mod ranged {
    architecture! {
        incoming(item = self::Secret) { allow_only(); expect(crate::ranged_user); }
        incoming(item = self::Open) { expect(crate::ranged_user); }
    }
    pub struct Secret;
    pub struct Open;
}
pub mod ranged_user {
    use crate::ranged::Secret;
    use crate::ranged::Open;
}

// One expect explained by another warning gets no unfulfilled_expect on top.
pub mod explained {
    architecture! {
        outgoing {
            expect(crate::missing);
            expect(self::inner);
            expect(crate::a::b);
            expect(crate::a::b);
        }
    }
    pub mod inner {}
}

// forbid cannot be lifted, and an expect as wide as the deny is ambiguous.
#[cfg(feature = "conflict")]
pub mod conflicts {
    architecture! { outgoing { forbid(crate::a); } }
    pub mod child {
        architecture! { outgoing { expect(crate::a::b); } }
    }
    pub mod same {
        architecture! { outgoing { deny(crate::legacy); expect(crate::legacy); } }
    }
}
