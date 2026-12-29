fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/skvoza-voice-clean.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/skvoza-voice-clean.ico")
            .set("FileDescription", "SKVOZA VOICE CLEAN — офлайн-диктовка")
            .set("ProductName", "SKVOZA VOICE CLEAN")
            .compile()
            .expect("Windows resource compiler");
    }
}
