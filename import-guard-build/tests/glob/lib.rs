mod ui {
    architecture! {
        outgoing { allow_only(crate::domain); deny(::image); allow(::unused); }
        for(**::widget) { outgoing { deny(::println); } }
        for(**::focus_state) { outgoing { deny(exact(super::widget::*::new)); } }
        for(*::widget) { outgoing { deny(::dbg); } }
    }
    pub(crate) fn f() {}
    pub(super) fn g() {}
    pub(in crate) fn h() {}
    fn render(view: Unknown) {
        match view { Ready(image) => render(image) }
    }
    mod widget {
        fn direct() { println!(); dbg!(); }
    }
    mod page {
        mod widget {
            pub struct A;
            impl A { pub fn new() -> Self { Self } pub fn ok() {} }
            fn nested() { println!(); dbg!(); }
        }
        mod focus_state {
            use super::widget::A;
            fn bad() { A::new(); }
            fn good() { A::ok(); }
        }
    }
    mod other { fn ok() { println!(); dbg!(); } }
    use image::Decoder;
}
