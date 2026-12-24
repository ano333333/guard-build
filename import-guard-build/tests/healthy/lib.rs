import_guard::architecture! {
    outgoing { deny(::std::process); deny_transitive(crate::clients::secret); }
    for(domain) { outgoing { deny_transitive(crate::clients); } }
    for(**::widget) { outgoing { deny(::println, crate::ui); } }
    acyclic();
}
mod domain {
    use import_guard::{architecture as rules};
    rules! {
        outgoing {
            allow_only(crate::vos, ::std);
            allow_only(exact(crate::vos::Id), ::std::fmt);
            deny(exact(crate::vos::Id::new));
        }
        incoming { allow_only(crate::app, crate::ui::**); }
        incoming(trait) { deny(crate::clients); }
    }
    #[cfg(feature = "strict")]
    rules! { outgoing { allow_only(crate::clients); } }
    use crate::vos::Id;
    pub struct User(pub Id);
    pub trait Store {}
}
mod vos {
    architecture! { outgoing { deny(crate::clients::Client, crate::**::widget); } }
    pub struct Id;
    impl Id {
        pub fn new() -> Self {
            Self
        }
    }
}
mod sealed {
    architecture! { outgoing { allow_only(); allow_only(crate::vos); } }
}
mod mixed {
    architecture! { outgoing { allow_only(crate::vos); allow_only(::std); deny(exact(crate::vos::*::new)); } }
}
mod ui {
    architecture! { outgoing { deny(crate::clients); allow(exact(crate::clients::Client)); } }
    use crate::clients::Client;
    use crate::domain::User;
    pub mod panel {
        pub mod widget {}
    }
}
mod app {}
mod clients {
    pub struct Client;
    pub mod secret {}
}
