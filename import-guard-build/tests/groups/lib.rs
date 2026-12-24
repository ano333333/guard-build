// Group targets: each rule is checked and shown with the targets its groups expand to.
architecture! {
    // A selector group with paths in it, and `self` for the path before the group.
    for(infra::{self, db, cache::{hot, cold}}) { outgoing { deny(::log::{info, warn}); } }
    for({domain::entities, shared}) { outgoing { deny(::rand); } }
}
mod domain {
    pub mod entities { pub struct User; fn f() { rand::random(); } }
    pub mod value_objects { pub struct Id; }
    pub mod services { pub struct Pricing; }
}
mod application {
    pub mod ports { pub trait Store {} }
    pub mod usecases { pub struct Run; }
}
mod shared { pub struct Clock; fn f() { rand::random(); } }
mod infra {
    fn f() { log::info(); log::debug(); }
    pub mod db { pub struct Pool; fn f() { log::warn(); } }
    pub mod http { pub struct Client; fn f() { log::warn(); } }
    pub mod filesystem { pub struct Disk; }
    pub mod cache {
        pub struct Lru;
        mod hot { fn f() { log::info(); } }
        mod cold { fn f() { log::error(); log::warn(); } }
        mod warm { fn f() { log::info(); } }
    }
}
mod service {
    architecture! {
        outgoing {
            deny(
                crate::infra::{db, http, filesystem},
                ::std::{fs, net, process},
                ::tokio::{fs, net},
            );
        }
    }
    use crate::infra::cache::Lru;
    use crate::infra::db::Pool;
    use crate::infra::filesystem::Disk;
    use std::collections::HashMap;
    use std::fs::File;
    use tokio::net::TcpStream;
    use tokio::sync::Mutex;
}
mod handler {
    architecture! {
        outgoing {
            allow_only(crate::{
                domain::{entities, value_objects},
                application::ports,
                shared,
            });
        }
    }
    use crate::application::ports::Store;
    use crate::application::usecases::Run;
    use crate::domain::entities::User;
    use crate::domain::services::Pricing;
    use crate::domain::value_objects::Id;
    use crate::shared::Clock;
    use std::fs::File;
}
mod relative {
    // `self` and `super` resolve from the owner after the group is expanded.
    architecture! {
        outgoing {
            deny(super::{shared, domain::{self, entities}}, direct(super::infra::{db, cache}));
            allow(::{std::fs, tokio});
        }
        incoming { deny(self::{self, inner::*}); }
    }
    use crate::domain::value_objects::Id;
    use crate::infra::cache::Lru;
    use crate::infra::db::Pool;
    use crate::shared::Clock;
    use std::fs::File;
    pub mod inner { pub mod leaf {} }
}
mod repeated {
    // The grouped deny and the same targets written one by one are one rule twice.
    architecture! {
        outgoing {
            deny(crate::infra::{db, http});
            deny(crate::infra::http, crate::infra::db);
            // A target written twice in one rule is one target.
            deny(crate::shared, crate::{shared, domain::{services, services}});
        }
    }
    use crate::infra::http::Client;
    use crate::shared::Clock;
}
