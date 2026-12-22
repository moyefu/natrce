fn main() {
    println!("cargo:rerun-if-changed=../../assets/molian.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winres::WindowsResource::new();
        if cfg!(unix) && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
            res.set_windres_path("x86_64-w64-mingw32-windres");
        }
        res.set_icon("../../assets/molian.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winres icon skipped: {}", e);
        }
    }
}
