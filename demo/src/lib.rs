mod data {
    import_guard::architecture! {
        incoming { allow_only(crate::consumer); }
        reexport { allow_only(exact(crate::api)); }
    }
    pub struct Value;
}

pub mod api {
    pub use crate::data::Value;
}

pub mod consumer {
    import_guard::architecture! {
        outgoing { allow_only(crate::data); }
    }
    use crate::api::Value;
    pub fn value() -> Value {
        Value
    }
}
