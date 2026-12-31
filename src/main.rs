#![cfg_attr(windows, windows_subsystem = "windows")]
mod desktop;
fn main() {
    if let Err(e) = desktop::run() {
        eprintln!("Dacton Voice — {e}");
        #[cfg(windows)]
        desktop::alert(&e);
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("notify-send")
            .args(["Dacton Voice", &e])
            .status();
    }
}
