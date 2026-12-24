// One declaration error per invocation; each is reported at its macro site.
// `super` above the crate root fails when resolving, after parsing succeeded.
architecture! { outgoing { deny(super::x); } }
mod empty_kinds { architecture! { incoming() { deny(crate::a); } } }
mod unknown_kind { architecture! { incoming(mod) { deny(crate::a); } } }
mod duplicate_kind { architecture! { incoming(fn, fn) { deny(crate::a); } } }
mod empty_choice { architecture! { for({}) { outgoing { deny(crate::a); } } } }
mod relative_target { architecture! { outgoing { deny(a::b); } } }
mod exact_two { architecture! { outgoing { deny(exact(crate::a, crate::b)); } } }
mod default_empty { architecture! { outgoing { default(); } } }
mod default_extra { architecture! { outgoing { default(local, deny, allow); } } }
mod default_action { architecture! { outgoing { default(maybe); } } }
mod default_incoming_external { architecture! { incoming { default(external, deny); } } }
mod default_domain { architecture! { outgoing { default(somewhere, deny); } } }
mod for_two { architecture! { for(a, b) { outgoing { deny(crate::a); } } } }
mod nested_for { architecture! { for(a) { for(b) { outgoing { deny(crate::a); } } } } }
mod acyclic_args { architecture! { acyclic(crate::a); } }
mod reexport { architecture! { reexport { deny(crate::a); } } }
mod sideways { architecture! { sideways { deny(crate::a); } } }
mod transitive_incoming { architecture! { incoming { deny_transitive(crate::a); } } }
mod forbid_empty { architecture! { outgoing { forbid(); } } }
mod transitive_external { architecture! { outgoing { deny_transitive(::std); } } }
mod transitive_empty { architecture! { outgoing { deny_transitive(); } } }
mod unknown_operation { architecture! { outgoing { permit(crate::a); } } }
mod missing_semicolon { architecture! { outgoing { deny(crate::a) } } }
mod selector_super {
    // Resolution runs once per selected module; both children fail the same way.
    architecture! { for(*) { outgoing { deny(super::super::super::x); } } }
    mod one {}
    mod two {}
}
mod valid { architecture! { outgoing { deny(crate::a); } } }
mod a {}
// A group ends its target, has at least one path and follows the prefix.
mod group_tail { architecture! { outgoing { deny(crate::{a, b}::c); } } }
mod group_empty { architecture! { outgoing { deny(crate::a::{}); } } }
mod group_prefix { architecture! { outgoing { deny({crate::a}); } } }
// direct(...) names definitions: of a local module, and for outgoing only.
mod direct_incoming { architecture! { incoming { deny(direct(crate::a)); } } }
mod direct_external { architecture! { outgoing { deny(direct(::std::fs)); } } }
// acyclic takes depth = N with N of 1 or more, and each named argument once.
mod acyclic_depth_zero { architecture! { acyclic(depth = 0); } }
mod acyclic_depth_twice { architecture! { acyclic(depth = 1, depth = 2); } }
mod acyclic_depth_negative { architecture! { acyclic(depth = -1); } }
mod acyclic_depth_text { architecture! { acyclic(depth = "1"); } }
