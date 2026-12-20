mod data;
mod api { pub use crate::data::Value; }
mod bad {
    import_guard::architecture! { outgoing { deny(crate::data); } }
    use crate::api::{Value as V};
    fn direct(_: crate::data::Value) {}
}
mod good { use crate::api::Value; }
mod leak { pub use crate::data::Value; }
mod restricted { pub(crate) use crate::api::Value; }
