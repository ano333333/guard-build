mod ui {
    architecture! {
        outgoing {
            allow(::std::fs);
            allow(::std::fs::read);
            deny(::std);
            deny(::std::fs::write);
        }
    }
    fn load() {
        std::fs::read("x");
    }
}
