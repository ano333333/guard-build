architecture! {
    for(ui) {
        outgoing { deny_transitive(crate::clients, reason = "ui reaches clients only through requests"); }
    }
    for(cyclic) { acyclic(reason = r#"keep "cyclic" one-way"#); }
}
mod ui {
    architecture! {
        outgoing {
            deny(crate::stores, reason = "change state through a Request");
            forbid(::std::fs, reason = "file access belongs to clients",);
            deny(crate::plain);
            allow(::unused, reason = "kept for the next migration");
            allow(::unexplained);
        }
    }
    use crate::stores::Store;
    use crate::plain::Plain;
    use crate::requests::Request;
    fn read() { let _ = std::fs::read("x"); }
    mod child {
        architecture! { outgoing { allow(crate::vos); } }
        use crate::stores::Store;
        use crate::vos::Id;
        fn read() { let _ = std::fs::read("y"); }
    }
}
mod only {
    architecture! { outgoing { allow_only(crate::vos, reason = "only value objects"); } }
    use crate::vos::Id;
    use crate::plain::Plain;
}
mod defaulted {
    architecture! {
        outgoing {
            default(local, deny, reason = "allow dependencies explicitly");
            allow(crate::vos);
        }
    }
    use crate::vos::Id;
    use crate::plain::Plain;
}
mod merged {
    architecture! {
        outgoing {
            allow_only(crate::vos);
            default(deny, reason = "the first reason of the shared default");
            default(local, deny, reason = "a later reason");
        }
    }
    use crate::vos::Id;
    use crate::plain::Plain;
    use ::serde::Serialize;
}
mod twice {
    architecture! {
        outgoing {
            deny(crate::plain, reason = "one");
            deny(crate::plain, reason = "another");
        }
    }
    use crate::plain::Plain;
    use crate::stores::Store;
}
mod stores {
    architecture! { incoming { deny(crate::twice, reason = "twice stays away from state"); } }
    pub struct Store;
}
mod requests { pub struct Request; use crate::clients::Client; }
mod clients { pub struct Client; }
mod plain { pub struct Plain; }
mod vos { pub struct Id; }
mod cyclic {
    mod a { pub struct A; use super::b::B; }
    mod b { pub struct B; use super::a::A; }
}
