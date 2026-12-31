//! Per-user login items only. OS state is authoritative, including changes made outside the app.
pub type Outcome = Result<bool, &'static str>;
const FAILED: &str = "Не удалось изменить автозапуск";
pub fn current() -> bool {
    if cfg!(test) {
        return false;
    };
    platform::current()
}
pub fn set(enable: bool) -> Outcome {
    if cfg!(test) {
        return Ok(enable);
    }
    platform::set(enable)
}

#[cfg(windows)]
mod platform {
    use super::*;
    use winreg::{
        RegKey,
        enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE},
    };
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "SKVOZA VOICE Clean (GigaAM v3)";
    fn command() -> Result<String, &'static str> {
        let exe = std::env::current_exe().map_err(|_| FAILED)?;
        let cmd = format!("\"{}\"", exe.to_str().ok_or(FAILED)?);
        if cmd.encode_utf16().count() > 260 {
            return Err("Слишком длинный путь для автозапуска");
        }
        Ok(cmd)
    }
    fn matches(key: &RegKey, name: &str, cmd: &str) -> bool {
        key.get_value::<String, _>(name)
            .is_ok_and(|s| s.eq_ignore_ascii_case(cmd))
    }
    pub fn current() -> bool {
        let Ok(cmd) = command() else { return false };
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(RUN, KEY_READ)
            .is_ok_and(|key| matches(&key, NAME, &cmd))
    }
    fn apply(key: &RegKey, name: &str, cmd: &str, enable: bool) -> Outcome {
        if enable {
            key.set_value(name, &cmd).map_err(|_| FAILED)?;
        } else if matches(key, name, cmd) {
            key.delete_value(name).map_err(|_| FAILED)?;
        }
        let got = matches(key, name, cmd);
        if got == enable { Ok(got) } else { Err(FAILED) }
    }
    pub fn set(enable: bool) -> Outcome {
        let cmd = command()?;
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = root
            .create_subkey_with_flags(RUN, KEY_READ | KEY_SET_VALUE)
            .map_err(|_| FAILED)?;
        apply(&key, NAME, &cmd, enable)
    }
    #[cfg(test)]
    #[test]
    fn isolated_login_entry() {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let path = format!(r"Software\SkvozaVoiceTest-{}", std::process::id());
        let (key, _) = root.create_subkey(&path).unwrap();
        let executable = r#""C:\Test folder\SKVOZA VOICE Clean (GigaAM v3).exe""#;
        assert_eq!(apply(&key, NAME, executable, true), Ok(true));
        assert_eq!(key.get_value::<String, _>(NAME).unwrap(), executable);
        assert_eq!(apply(&key, NAME, executable, false), Ok(false));
        assert!(key.get_value::<String, _>(NAME).is_err());
        drop(key);
        root.delete_subkey(path).unwrap();
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::{
        fs,
        path::{Path, PathBuf},
    };
    fn path() -> Option<PathBuf> {
        let root = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(root.join("autostart/app.skvoza.voice.gigaam.desktop"))
    }
    fn entry_for(exe: &Path) -> Option<String> {
        let exe = if exe.parent() == Some(Path::new("/usr/bin")) {
            Path::new("skvoza-voice-clean-gigaam")
        } else {
            exe
        };
        let path = exe.to_str()?;
        if path.contains(['\n', '\r']) {
            return None;
        }
        let escaped = path
            .replace('\\', "\\\\\\\\")
            .replace('"', "\\\\\"")
            .replace('$', "\\\\$")
            .replace('\u{60}', "\\\\\u{60}")
            .replace('%', "%%");
        Some(format!(
            "[Desktop Entry]\nType=Application\nName=SKVOZA VOICE Clean (GigaAM v3)\nExec=\"{escaped}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
        ))
    }
    fn entry() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        entry_for(&exe)
    }
    pub fn current() -> bool {
        let (Some(p), Some(data)) = (path(), entry()) else {
            return false;
        };
        fs::read_to_string(p).is_ok_and(|s| s == data)
    }
    pub fn set(enable: bool) -> Outcome {
        let file = path().ok_or(FAILED)?;
        if enable {
            let parent = file.parent().ok_or(FAILED)?;
            fs::create_dir_all(parent).map_err(|_| FAILED)?;
            let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| FAILED)?;
            use std::io::Write;
            tmp.write_all(entry().ok_or(FAILED)?.as_bytes())
                .map_err(|_| FAILED)?;
            tmp.persist(&file).map_err(|_| FAILED)?;
        } else if current() {
            fs::remove_file(file).map_err(|_| FAILED)?;
        }
        if current() == enable {
            Ok(enable)
        } else {
            Err(FAILED)
        }
    }
    #[cfg(test)]
    #[test]
    fn system_install_uses_command_name() {
        let system = entry_for(Path::new("/usr/bin/skvoza-voice-clean-gigaam")).unwrap();
        assert!(system.contains("Exec=\"skvoza-voice-clean-gigaam\"\n"));
        let portable = entry_for(Path::new("/tmp/skvoza-voice-clean-gigaam")).unwrap();
        assert!(portable.contains("Exec=\"/tmp/skvoza-voice-clean-gigaam\"\n"));
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use objc2::{
        class, msg_send,
        runtime::{AnyObject, Bool},
    };
    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}
    fn service() -> *mut AnyObject {
        unsafe { msg_send![class!(SMAppService), mainAppService] }
    }
    fn status() -> isize {
        unsafe { msg_send![service(), status] }
    }
    pub fn current() -> bool {
        status() == 1
    }
    pub fn set(enable: bool) -> Outcome {
        let error = std::ptr::null_mut::<*mut AnyObject>();
        let ok: Bool = unsafe {
            if enable {
                msg_send![service(),registerAndReturnError:error]
            } else {
                msg_send![service(),unregisterAndReturnError:error]
            }
        };
        if enable && status() == 2 {
            return Err("Разрешите автозапуск в настройках macOS");
        }
        if ok.as_bool() && current() == enable {
            Ok(enable)
        } else {
            Err(FAILED)
        }
    }
}
