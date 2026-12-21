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
    }
}
// Glob imports still add their candidates for bare names and paths.
mod c {
    use std::collections::*;
    fn f(m: HashMap<u8, u8>) {
        assert!(contains(&m));
        use std::*;
        fs::metadata(".");
    }
}
