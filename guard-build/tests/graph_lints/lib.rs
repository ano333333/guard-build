// Graph constraints declared twice, and graph constraints that cannot apply.
mod ui {
    architecture! { acyclic(); }
    architecture! { acyclic(); outgoing { deny_transitive(crate::db); deny_transitive(crate::db); } }
    mod a { pub struct A; fn f(_: super::b::B) {} }
    mod b { pub struct B; fn f(_: super::a::A) {} }
}
mod leaf {
    architecture! { outgoing { deny_transitive(crate::leaf::inner, crate::missing); } }
    mod inner {}
}
mod db {}
