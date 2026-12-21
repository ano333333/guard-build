architecture! { outgoing { allow_only(); } }
use std::fmt;
mod a {
    use crate::b::B;
    use std::fs::read;
}
mod b { pub struct B; }
