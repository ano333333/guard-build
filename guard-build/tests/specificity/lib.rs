mod example {
    architecture! {
        outgoing {
            deny(::std);
            allow(::std::string);
            deny(exact(::std::string::String::new));
        }
    }
    use std::string::String;
    fn check() {
        String::new();
        std::fs::read(".");
        std::string::String::from("ok");
        ratatui::Frame::new();
    }
}
mod limited {
    architecture! { outgoing { allow_only(::std::string); deny(::std); } }
    use std::string::String;
    use ratatui::Frame;
}
mod glob {
    architecture! { outgoing {
        allow(::lib::*::widget);
        deny(::lib::**::widget);
    } }
    use lib::ui::widget::Allowed;
    use lib::ui::sub::widget::Denied;
}
mod intersection {
    architecture! { outgoing {
        allow_only(::std, ::image);
        allow_only(::std, ::tokio);
        allow(::image);
    } }
    use std::fmt;
    use image::Reader;
    use tokio::task;
}
mod reversed {
    architecture! { outgoing { allow(::std::string); deny(::std); } }
    use std::string::String;
}
