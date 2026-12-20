mod model {
    pub struct Widget;
    impl Widget { pub fn new() -> Self { Self } }
    pub const N: usize = 1;
    pub fn run() {}
}
mod layer {
    architecture! {
        outgoing { deny(super::model, ::std::io::stdout, ::println, ::dbg, ::tokio); }
        incoming { deny(crate::other); }
        reexport { deny(crate::leak); }
    }
    pub mod child {
        pub struct Data;
        pub fn internal() { super::sibling::ok(); }
        use std::{io, fs};
        use tokio::{task, time as clock};
        fn external() { io::stdout(); }
        fn macro_call() { println!("x"); }
        fn native() {
            #[cfg(feature="native")]
            crate::model::run();
        }
        #[cfg(target_os="linux")]
        fn linux() { crate::model::N; }
        #[cfg(test)]
        fn ignored() { dbg!(); }
        fn via_alias() { clock::sleep(); }
    }
    mod sibling {
        architecture! { outgoing { allow(super::super::model); deny(exact(crate::model::Widget::new)); } }
        use crate::model::Widget as W;
        pub fn ok() { crate::model::run(); }
        fn bad() { W::new(); }
    }
}
mod other { use crate::layer::child::Data; }
mod leak { pub use crate::layer::child::Data; }
mod limited {
    architecture! { outgoing { allow_only(crate::model); } }
    use std::io;
    fn bad() { crate::layer::child::internal(); }
}
mod foreign {
    architecture! { outgoing { allow_only(::std); } }
    use std::io;
    use crate::model::Widget;
    use tokio::task;
}
mod exceptions {
    architecture! { outgoing { deny(::image, ::std::fs); } }
    mod inner {
        architecture! {
            outgoing { allow(::image); deny(exact(::image::ImageReader::new)); }
        }
        use image::ImageReader as Reader;
        fn check() { Reader::new(); }
        fn fallback() { std::fs::read(); }
    }
}
