import_guard::architecture! {
    incoming { allow_only(crate::good); }
    reexport { allow_only(exact(crate::api)); }
}
pub struct Value;
