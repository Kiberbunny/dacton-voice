# SKVOZA VOICE Clean (GigaAM v3)

**English** · [Русский](README.md)

Press **Ctrl + Shift + Space**, speak, then press the shortcut again. SKVOZA VOICE Clean (GigaAM v3) types into the active text field on Windows and Linux. Offline speech recognition uses Sber's **GigaAM v3 (`int8` ONNX, e2e CTC)** model with punctuation, embedded directly into the executable and supporting Russian only. The embedded Silero VAD detector trims silence before and after the phrase.

> The `feat/gigaam-v3` branch uses Sber's **GigaAM v3** model and is **Russian-only**. The main `main` branch uses TinyASR and supports Russian, English and Ukrainian. The GigaAM v3 build installs separately (`skvoza-voice-clean-gigaam`) and can run alongside the TinyASR build. On first launch the model is unpacked into the app data folder; no internet connection is needed.

![Dictation indicator with a microphone, live audio level and timer](docs/dictation.gif)

## Download

Ready builds are published in the [releases section](https://github.com/Kiberbunny/skvoza-voice-clean/releases). GitHub Actions builds the project for these platforms:

| Platform | Format |
| --- | --- |
| Windows 10 / 11 · x64 | EXE |
| Windows 10 / 11 · ARM64 | EXE |
| Linux · x64 | binary, `.deb` and AppImage |
| Linux · ARM64 | binary, `.deb` and AppImage |

On Windows the EXE is self-contained: `DirectML.dll` is embedded and unpacked on startup. On Wayland, paste the finished transcript with **Ctrl + V**. Run the AppImage after `chmod +x skvoza-voice-clean-gigaam-linux-*.AppImage`.

## First dictation

1. Open SKVOZA VOICE Clean (GigaAM v3). Settings appear on first launch and the embedded GigaAM v3 model is unpacked in the background into the app data folder. Choose your microphone and check the shortcut. The interface is in Russian.
2. Close settings with **Esc** or the close button. The app stays in the system tray.
3. Place the caret where you want the text. Press and release **Ctrl + Shift + Space**. Wait for the microphone and timer, then speak. Keep the same field focused.
4. Press the shortcut again or click the stop button. GigaAM v3 recognizes the whole phrase, adds punctuation and inserts the finished text. The app does not press Enter.

Drag the dots or level meter to move the indicator. The app remembers the position. Click **К курсору** in settings to put it back by the cursor. To cancel, press Esc or right-click the indicator. Text already entered can remain if the editor cannot verify it. On Wayland, use `skvoza-voice-clean-gigaam --cancel`.

## Settings

Click the tray icon to reopen settings. Changes apply immediately. Right-click for quick actions and **Выйти** (Quit).

![SKVOZA VOICE Clean (GigaAM v3) settings](docs/panel.png)

| Control | What it does |
| --- | --- |
| Микрофон | Follow the system input or pick a specific device. If a selected device is disconnected, reconnect it or switch back to the system input. |
| Язык | Fixed to **Только русский (GigaAM v3)**. There is no language selector; the model recognizes Russian only. |
| Горячие клавиши | Click the shortcut and press a new combination. Esc cancels and Backspace restores the default. If registration fails, the old shortcut stays active. On Wayland, use the desktop shortcut dialog. |
| Вводить по ходу речи | Off by default: batch mode recognizes and inserts the whole phrase after recording stops. |
| Предлагать копирование | Show a copy prompt when automatic typing fails. Off by default, including after an update. Available on systems with a floating indicator. Click **Скопировать диктовку** to copy or × to dismiss. The prompt closes after copying or after 15 seconds. |
| Запускать при входе в систему | Start at login for your user account. Off by default. Turn it off before moving the app and back on from the new location. |
| Цвет акцента | Select a preset or type a six-digit hex color for the controls and recording indicator. |

## Windows 10 and 11 · x64 and ARM64

Extract the ZIP and run **skvoza-voice-clean-gigaam.exe**. Builds are available for x64 and ARM64. No installation or administrator privileges are required. `DirectML.dll` is embedded in the EXE and unpacked next to it on launch (or into `%LOCALAPPDATA%\SKVOZA VOICE GigaAM\bin` if the executable folder is read-only). Allow desktop apps to use your microphone. Normal dictation leaves the clipboard intact.

GigaAM v3 works in batch mode: after you stop recording, Silero VAD trims silence, the completed phrase is recognized and inserted as a whole. In compatible UI Automation fields, including Chromium editors, the app verifies the text before the caret before inserting it. A change of focus, a manual selection or a mismatch stops automatic replacement.

To update, quit from the tray, replace the EXE and launch it again. Keep the same filename and location if you use launch at login.

## Linux · x64 and ARM64

Install the `.deb` package on Ubuntu or Debian:

```sh
sudo apt install ./skvoza-voice-clean-gigaam-linux-*.deb
```

For Arch Linux, use the included `packaging/arch/PKGBUILD` (x86_64 and aarch64):

```sh
cd packaging/arch
makepkg -si
```

After installation, the app appears in the application menu as **SKVOZA VOICE Clean (GigaAM v3)** and can be launched with `skvoza-voice-clean-gigaam`. You can also extract an archive and run `./skvoza-voice-clean-gigaam`. For settings without a tray icon, run `skvoza-voice-clean-gigaam --settings`. The tray uses StatusNotifierItem and session D-Bus. For audio, install the PulseAudio tools (`pactl` and `parec`), PipeWire tools (`pw-dump` and `pw-record`), or ALSA's `arecord`.

**X11.** The app uses XTEST to paste confirmed phrases with Ctrl + V. This replaces the contents of the system clipboard. Use the tray's copy action for editors with a different paste shortcut.

**Wayland.** Install `wl-clipboard`. Click **Назначить…** to assign a shortcut through the GlobalShortcuts portal. If unavailable, bind a desktop shortcut to `skvoza-voice-clean-gigaam --toggle` (or the full path to the binary). Press once to record and again to copy the transcript. Paste it with **Ctrl + V**. Without XWayland, recording status uses `notify-send` notifications.

## Privacy and text entry

The microphone opens when you start recording. A session lasts up to about five minutes. The app keeps the latest transcript in memory for up to five minutes for the copy action. It does not archive recordings or transcripts on disk. The GigaAM v3 model is embedded into the executable and unpacked into the app data folder on first launch; the app uses no network. Your editor and clipboard manager may keep their own history.

In compatible Windows fields, the app reads the active text to check the caret and safely revise recent words. Other editors may receive only confirmed phrases. If verification fails, copy the last dictation from the tray and review any text already typed before pasting. A selection can be replaced by the first insertion. Avoid dictating into password fields.

On Windows, the app gives the editor up to 1.2 seconds to reflect its last edit. Recognition continues during that interval. If automatic typing stops, **Без ввода** appears under the meter. If the audio stream fails, the app keeps the text already entered. You can copy the latest transcript from the tray for up to five minutes even if the prompt is off or has already closed.

## Build and test

Install stable Rust. On Windows, install the MSVC build tools and Windows SDK. The repository contains the embedded Silero VAD model. Before building, place GigaAM v3 (`int8` ONNX) files into `models/gigaam-v3/` (`model.int8.onnx` and `vocab.txt`); CI downloads them from `istupakov/gigaam-v3-onnx` with caching and embeds them via `include_bytes!`. On Linux install `build-essential`, `pkg-config`, `libasound2-dev`, `libdbus-1-dev`, `libx11-dev`, `libxtst-dev` and `libssl-dev`.

```sh
cargo build --release --locked
cargo test --release --locked
cargo run --release --example check -- sample.wav ru
```

To build a `.deb` package, install `cargo-deb`, build the binary and package it:

```sh
cargo build --release --locked
cargo deb --no-build --locked
```

For Arch Linux, use `packaging/arch/PKGBUILD`. For ARM64 cross-compilation, install the `aarch64-unknown-linux-gnu` target and a matching linker. See the [test report in Russian](docs/TESTS.md) for tested environments and limitations.

## License

SKVOZA VOICE Clean (GigaAM v3) is released under [GPL-3.0-or-later](LICENSE). Speech recognition uses the **GigaAM v3 (`int8` ONNX, e2e CTC)** model from [istupakov/gigaam-v3-onnx](https://huggingface.co/istupakov/gigaam-v3-onnx), embedded into the executable. ONNX inference uses [transcribe-rs](https://github.com/cjpais/transcribe-rs) and ONNX Runtime. `silero_vad.onnx.gz` (Silero VAD) and the TinyASR VAD parser are embedded as well. See [third-party notices](THIRD-PARTY.txt).
