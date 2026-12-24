architecture! {
    for(entities) { outgoing { deny_transitive(super::clients, exact(super::store::Secret)); } }
}
mod entities {
    mod child {
        architecture! { outgoing { allow(crate::vos); } }
        use crate::vos::Id;
        use crate::detour::Long;
        #[cfg(feature="direct")]
        use crate::clients::api::Client;
    }
}
mod detour {
    pub struct Long;
    use crate::vos::Id;
}
mod vos {
    pub struct Id;
    use crate::detour::Long;
    pub use crate::clients::api::Client;
    use crate::store::Public;
    #[cfg(feature="secret")]
    use crate::store::Secret;
}
mod clients { pub mod api { pub struct Client; } }
mod store { pub struct Public; pub struct Secret; }
