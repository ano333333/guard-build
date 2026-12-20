architecture! { for(ui) { acyclic(); } }
mod ui {
    pub mod app {
        pub struct App;
        pub use super::issue::Issue;
        use crate::outside::External;
    }
    pub mod issue {
        pub struct Issue;
        use super::request::Request;
    }
    pub mod request {
        pub struct Request;
        #[cfg(feature="cycle")]
        use super::app::App;
    }
    mod leaf { use super::issue::Issue; use super::request::Request; }
}
mod outside { pub struct External; use crate::ui::app::App; }
