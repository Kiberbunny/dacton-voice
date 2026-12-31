#![cfg_attr(windows, windows_subsystem = "windows")]
mod desktop;
fn main() {
    if let Err(e) = desktop::run() {
        eprintln!("SKVOZA VOICE Clean (GigaAM v3) — {e}");
        #[cfg(windows)]
        desktop::alert(&e);
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("notify-send")
            .args(["SKVOZA VOICE Clean (GigaAM v3)", &e])
            .status();
    }
}
