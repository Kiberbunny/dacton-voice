fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/dacton-voice.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/dacton-voice.ico")
            .set("FileDescription", "Dacton Voice — офлайн-диктовка")
            .set("ProductName", "Dacton Voice")
            .compile()
            .expect("Windows resource compiler");
    }
}
