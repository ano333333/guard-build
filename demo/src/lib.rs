mod data {
    import_guard::architecture! {
        incoming(inherent) { allow_only(crate::consumer); }
        incoming(trait) { allow_only(crate::consumer); }
        incoming { allow_only(crate::consumer, exact(crate::api)); }
    }
    pub struct Value;
    impl Value {
        pub fn create() -> Self {
            Self
        }
    }
    pub trait ReadValue {
        fn read(&self) -> u32;
    }
    impl ReadValue for Value {
        fn read(&self) -> u32 {
            42
        }
    }
}

pub mod api {
    pub use crate::data::Value;
}

pub mod consumer {
    import_guard::architecture! {
        outgoing { allow_only(crate::data); }
    }
    use crate::api::Value;
    use crate::data::ReadValue;
    pub fn read() -> u32 {
        value().read()
    }
    pub fn value() -> Value {
        Value::create()
    }
}
