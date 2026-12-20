architecture! {
    for({stores, widgets,}) { outgoing { deny(::image); } }
    for(stores) { outgoing { allow(::image::DynamicImage); } }
    for({stores, widgets}::**::{widget, panel}) { outgoing { deny(::println); } }
}
mod stores {
    use image::Reader;
    mod terminal_image {
        architecture! { outgoing { allow(exact(::image::DynamicImage)); } }
        use image::{DynamicImage, Reader};
    }
    mod widget { fn show() { println!(); } }
}
mod widgets {
    use image::Reader;
    mod ui {
        mod panel { fn show() { println!(); } }
        mod other { fn show() { println!(); } }
    }
}
mod other { use image::Reader; mod widget { fn show() { println!(); } } }
