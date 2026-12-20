import_guard::architecture! {
    incoming { allow_only(crate::good, exact(crate::api)); }
}
pub struct Value;
