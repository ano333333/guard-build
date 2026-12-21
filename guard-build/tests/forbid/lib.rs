mod store {
    pub struct Db;
    pub mod cache { pub struct Hot; }
}
mod model { pub struct M; }
mod outer { pub mod secret { pub struct Q; } }
mod app {
    architecture! {
        outgoing { forbid(crate::store, ::std::fs, crate::**::secret); }
        incoming { forbid(crate::plugins); }
        incoming(fn) { forbid(crate::ui); }
    }
    pub fn run() {}
    pub struct S;
    pub mod vault { pub mod secret { pub struct K; } }
    pub mod core {
        // default(allow) is only a fallback, and allow(crate::app::**) meets the
        // forbidden crate::**::secret only inside app, where app's rules never apply.
        architecture! {
            outgoing {
                default(allow);
                deny(crate::model);
                allow(crate::app::**);
                forbid(::std::fs::read);
            }
        }
        use crate::store::Db;
        use crate::model::M;
        use crate::outer::secret::Q;
        use crate::app::vault::secret::K;
        use std::fs::read;
        use std::fmt;
    }
}
mod plugins { use crate::app::S; }
mod ui { pub fn f() { crate::app::run(); } }
// A parent's allow does not lift a child's forbid, and a sibling's allow is unaffected.
mod parent {
    architecture! { outgoing { allow(crate::store); } }
    pub mod child {
        architecture! { outgoing { forbid(crate::store::cache); } }
        use crate::store::cache::Hot;
        use crate::store::Db;
    }
}
mod sibling {
    architecture! { outgoing { allow(crate::store); } }
    use crate::store::Db;
}

#[cfg(feature = "lint")]
mod inert {
    architecture! { outgoing { forbid(self::inner); } incoming { forbid(::std); } }
    pub mod inner {}
}

#[cfg(feature = "conflict")]
mod clash {
    architecture! {
        outgoing { forbid(crate::store, ::std::fs); allow(crate::store::cache); }
        incoming { forbid(crate::plugins::*); }
        for(kid) { outgoing { allow(super::super::store::cache, ::std); } }
    }
    pub mod kid {
        architecture! {
            outgoing { allow_only(crate::store); }
            incoming { allow(crate::**::extra); }
            // incoming(kind) is judged apart from incoming.
            incoming(struct) { allow(crate::plugins); }
        }
    }
}
