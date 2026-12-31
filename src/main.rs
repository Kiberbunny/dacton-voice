#![cfg_attr(windows, windows_subsystem = "windows")]
mod desktop;

#[cfg(target_os = "windows")]
fn prepare_directml() {
    use std::ffi::OsStr;
    use std::fs;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    const DIRECTML: &[u8] = include_bytes!("../vendor/directml/DirectML.dll");

    fn write_dll(dir: &Path, target: &Path) -> std::io::Result<()> {
        if fs::metadata(target).is_ok_and(|m| m.len() == DIRECTML.len() as u64) {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        let temp = dir.join(format!("DirectML.{}.tmp", std::process::id()));
        fs::write(&temp, DIRECTML)?;
        if fs::rename(&temp, target).is_err() {
            let _ = fs::remove_file(&temp);
            fs::write(target, DIRECTML)?;
        }
        Ok(())
    }

    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        && write_dll(&dir, &dir.join("DirectML.dll")).is_ok()
    {
        return;
    }

    if let Some(dir) = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|root| root.join("SKVOZA VOICE GigaAM").join("bin"))
        && write_dll(&dir, &dir.join("DirectML.dll")).is_ok()
    {
        let wide: Vec<u16> = OsStr::new(&dir)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            windows_sys::Win32::System::LibraryLoader::SetDllDirectoryW(wide.as_ptr());
        }
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    prepare_directml();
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
