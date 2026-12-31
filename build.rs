fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/dacton-voice.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/dacton-voice.ico")
            .set("FileDescription", "Dacton Voice (GigaAM v3) — офлайн-диктовка")
            .set("ProductName", "Dacton Voice (GigaAM v3)")
            .compile()
            .expect("Windows resource compiler");
        // DirectML.dll is embedded into the executable and extracted in main() before ort starts.
        // Delay-loading keeps the Windows loader from requiring the DLL before main() runs.
        println!("cargo:rustc-link-arg=/DELAYLOAD:DirectML.dll");
        println!("cargo:rustc-link-lib=delayimp");
    }
}
