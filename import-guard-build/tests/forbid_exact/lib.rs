mod infra {
    pub fn query() {}
    pub mod sub {
        pub fn get() {}
    }
    pub struct Store;
    impl Store {
        pub fn new() -> Self {
            Self
        }
    }
}

mod domain {
    architecture! {
        outgoing { forbid(exact(crate::infra), direct(crate::infra)); }
        incoming { forbid(exact(crate::infra)); allow(crate::infra::query); }
    }
    mod child {
        architecture! { outgoing { allow(crate::infra::sub); } }
        #[cfg(feature = "conflict")]
        architecture! { outgoing { allow(crate::infra::query); } }
    }
}

mod separate {
    architecture! {
        outgoing {
            forbid(exact(crate::infra::Store), direct(self));
            allow(crate::infra::Store::new, self::local);
        }
    }
    fn local() {}
}

#[cfg(feature = "conflict")]
mod reverse {
    architecture! {
        outgoing {
            forbid(crate::infra::query);
            allow_only(direct(crate::*));
        }
    }
}
