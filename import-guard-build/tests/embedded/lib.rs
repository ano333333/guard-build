mod stores { pub struct T; pub fn probe_default() -> u8 { 0 } }
mod entities {
    architecture! { outgoing { deny(::std::fs, ::println, crate::stores); } }
    extern crate std as system;
    fn probe() {
        format!("{:?}", std::fs::metadata("."));
        assert!(std::fs::read(".").is_ok());
        tokio::select! { _ = std::fs::read(".") => println!("x") }
        { use std::*; fs::metadata("."); }
        std::r#fs::metadata(".");
        system::fs::read(".");
        format!("std::fs::metadata");
    }
    #[serde(try_from = "Vec<crate::stores::T>")]
    struct Probe {
        #[serde(default = "crate::stores::probe_default")]
        n: u8
    }
    #[test] fn ignored(){std::fs::metadata(".");}
    #[tokio::test] async fn ignored_async(){println!("x");}
}
