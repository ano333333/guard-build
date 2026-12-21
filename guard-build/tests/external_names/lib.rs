#![cfg_attr(feature = "core", no_std)]
architecture! { outgoing { allow_only(::std); } }
// Without std loaded, none of these prelude names and methods is an external path.
mod a {
    pub fn local(x: u8) -> Option<String> {
        let v: Vec<u8> = vec![x];
        assert!(v.is_empty() || helper(x));
        Some(format!("{}", v.len()))
    }
    fn helper(_: u8) -> bool { true }
    pub struct Unit;
}
// Imports, crate-qualified paths and macro names stay external.
mod b {
    use other::{helper, Widget};
    use serde::Deserialize;
    struct Local;
    impl Local {
        fn new() -> Self { Self }
        fn run(&self, w: Widget, o: Option<Local>) {
            assert!(helper() && matches!(o, Some(_)));
            dbg!(Self::new(), self.run(w, None));
            tokio::spawn(async {});
            tokio::select! { _ = tokio::time::sleep(1) => {} }
            println!("{}", a.b().c::<T>().len());
            assert!(x.await.foo().0.bar::<u8>() == 0..len(x));
            log::info!("{}", serde_json::to_string(&w).is_ok());
        }
    }
    #[derive(Deserialize)]
    #[serde(try_from = "Vec<crate::a::Unit>", into = "Raw")]
    struct Typed {
        #[serde(with = "serde_bytes", default = "default_value")]
        bytes: Vec<u8>,
        #[serde(default = "Default::default", into = "Option<String>")]
        name: String,
    }
}
// Glob imports still add their candidates for bare names and paths.
mod c {
    use std::collections::*;
    fn f(m: HashMap<u8, u8>) {
        assert!(contains(&m) && local_fn());
        use std::*;
        fs::metadata(".");
    }
    fn local_fn() -> bool { true }
}
// Prelude paths are std paths; primitives, generic parameters and local types are not
// external, even with an unresolved trailing segment.
mod d {
    #[derive(Default, PartialEq)]
    pub struct AppConfig { n: u16 }
    pub fn build<T: From<u8> + Clone + Default + PartialEq, F: FnOnce() -> T>(
        f: F,
    ) -> Option<F::Output> {
        let v: Vec<u8> = Vec::new();
        let _ = Box::new(1u8);
        let _ = String::new();
        let o: Option<u8> = None;
        let _ = Option::is_none(&o);
        let _: Result<u8, ()> = Ok(1);
        let _ = Err::<u8, ()>(());
        let _: u32 = Into::into(1u8);
        let _ = Iterator::next(&mut v.iter());
        let _ = (u16::MAX, usize::from(1u8), str::len("x"));
        let t = T::from(1);
        let _ = AppConfig::default();
        assert!(T::default() == t && AppConfig::default() == AppConfig { n: u16::MAX });
        let _ = vec![Some(t.clone()), None, Option::Some(T::from(2))];
        drop(v);
        let _ = size_of::<u8>();
        Some(f())
    }
}
// Local items named like prelude items shadow the prelude.
mod e {
    pub struct Vec;
    impl Vec {
        pub fn new() -> Self { Vec }
    }
    pub enum Option { Nope }
    fn f() -> Option {
        let _ = Vec::new();
        assert!(matches!(Option::Nope, Option::Nope));
        Option::Nope
    }
}
// Imports shadow the prelude and std macros; local macros stay local.
mod f {
    use super::e::Vec;
    use other::{format, Option};
    macro_rules! vec { () => { 0 } }
    fn g() -> Option<u8> {
        let _ = Vec::new();
        let _ = format!("x");
        println!("{}", vec![]);
        tokio::spawn(async { println!("{:?}", Option::make()) });
        Option::make()
    }
}
// deny(::println) keeps working; std::fs is caught with and without an import. ::vec
// still denies only the macro, not the std::vec module.
mod h {
    import_guard::architecture! { outgoing { deny(::println, ::std::fs, ::vec); } }
    fn x() {
        println!("still denied");
        let _ = std::fs::read("a");
        eprintln!("allowed");
        let _: Vec<u8> = vec![];
    }
    mod inner {
        use std::fs;
        fn y() {
            let _ = fs::read("b");
            assert!(fs::write("c", "").is_ok());
        }
    }
}
