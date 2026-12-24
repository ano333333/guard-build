#![cfg_attr(feature = "core", no_std)]
architecture! { outgoing { allow_only(::std, ::core, ::dep); } }
// Crate-qualified paths, imports from crates and their glob candidates stay external
// with a known extern set; the bare `::Widget::new` guess does not.
mod a {
    use dep::prelude::*;
    use renamed::Client;
    pub fn f(c: Client) {
        let _ = Widget::new();
        let _ = serde::de::from(c);
        let _ = core::mem::take(&mut 1u8);
        let _ = alloc::vec::Vec::<u8>::new();
    }
}
// Names a derive generates are not rooted at a crate.
mod b {
    #[derive(dep::Builder)]
    pub struct Config {
        n: u8,
    }
    fn f() {
        let _ = ConfigBuilder::default().n(1);
        dep::build!(ConfigBuilder::new());
    }
}
// Paths rooted at a module or a type the local check cannot see are not crates either,
// while absolute paths and bare macro names keep their `::name` form.
mod c {
    pub fn g<T: Iterator>(x: Option<<T as Iterator>::Item>) {
        let _ = helpers::parse(x.is_some());
        let _ = ::unknown::thing();
        let _ = ::dep::thing();
        legacy_macro!();
        use helpers::Mode::*;
        let _ = Fast::speed();
    }
}
