#[cfg(feature = "rules")]
import_guard::architecture! { outgoing { deny(::std::process); } }
mod model {
    pub struct Value;
}
