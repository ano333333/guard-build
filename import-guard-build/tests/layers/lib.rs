// acyclic(depth = N) checks the modules of the first N levels below the owner.
// a and b depend on each other, but no module of them is on a cycle.
mod layered {
    architecture! {
        acyclic();
        acyclic(reason = "layers depend one way", depth = 1);
        acyclic(depth = 2);
    }
    mod a {
        pub mod one { pub struct One; fn f(_: crate::layered::b::one::One) {} }
        pub mod two { pub struct Two; fn f(_: crate::layered::b::one::One) {} }
    }
    mod b {
        pub mod one { pub struct One; }
        pub mod two { fn f(_: crate::layered::a::two::Two) {} }
    }
}
// A cycle inside one layer is a cycle of modules only.
mod inner {
    architecture! { acyclic(); acyclic(depth = 1); }
    mod a {
        pub mod one { pub struct One; fn f(_: super::two::Two) {} }
        pub mod two { pub struct Two; fn f(_: super::one::One) {} }
    }
}
// Only references inside features count: p and q are a cycle, while x -> outside -> z
// -> x leaves features.
mod scoped {
    architecture! { for(features) { acyclic(depth = 1); } }
    mod features {
        mod p {
            pub mod deep { pub struct P; fn f(_: crate::scoped::features::q::deep::Q) {} }
            pub mod other { pub struct O; }
        }
        mod q {
            pub mod deep { pub struct Q; }
            pub mod other { fn f(_: crate::scoped::features::p::other::O) {} }
        }
        pub mod x { pub struct X; fn f(_: crate::scoped::outside::Y) {} }
        pub mod z { pub struct Z; fn f(_: super::x::X) {} }
    }
    mod outside { pub struct Y; fn f(_: super::features::z::Z) {} }
}
// The owner is a vertex of its own.
mod rooted {
    architecture! { acyclic(depth = 1); }
    pub use a::deep::X;
    pub struct Error;
    mod a {
        pub mod deep { pub struct X; fn f(_: crate::rooted::Error) {} }
    }
}
// The same depth twice repeats a rule, another depth does not; without a submodule
// there is one vertex.
mod repeated {
    architecture! { acyclic(depth = 1); acyclic(depth = 1); acyclic(depth = 2); acyclic(); }
    mod a {}
}
mod leaf {
    architecture! { acyclic(depth = 3); }
}
// Every repetition is reported, each against the first rule it repeats.
mod thrice {
    architecture! {
        acyclic(depth = 1);
        acyclic(depth = 1);
        acyclic(depth = 1);
    }
    mod a {}
}
