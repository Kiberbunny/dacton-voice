# Dacton Voice (GigaAM v4)

[![GitHub Release](https://img.shields.io/github/v/release/Kiberbunny/dacton-voice?include_prereleases&label=release)](https://github.com/Kiberbunny/dacton-voice/releases)
[![Build Status](https://img.shields.io/github/actions/workflow/status/Kiberbunny/dacton-voice/build.yml?branch=feat%2Fgigaam-v4&label=build)](https://github.com/Kiberbunny/dacton-voice/actions/workflows/build.yml)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
[![Platform: Windows | Linux x64/ARM64](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20x64%2FARM64-informational)](https://github.com/Kiberbunny/dacton-voice/releases)

**English** · [Русский](README.md)

Press **Ctrl + Shift + Space**, speak, then press the shortcut again. Dacton Voice (GigaAM v4) types into the active text field on Windows and Linux. Offline speech recognition uses Sber's bilingual **GigaAM v4 (`ctc-e2e`, `int8` ONNX)** model with punctuation, embedded directly into the executable and natively supporting Russian and English in one stream. The embedded Silero VAD detector trims silence before and after the phrase.

> The `feat/gigaam-v4` branch uses Sber's **GigaAM v4** model and natively recognizes **Russian and English** in one stream. The main `main` branch uses TinyASR and supports Russian, English and Ukrainian. The GigaAM v4 build installs separately (`dacton-voice-gigaam`) and can run alongside the TinyASR build. On first launch the model is unpacked into the app data folder; no internet connection is needed.

### Choose a version

| Version | Size | Languages | Input mode | Best for |
| --- | --- | --- | --- | --- |
| **[Dacton Voice (TinyASR)](https://github.com/Kiberbunny/dacton-voice/tree/main)** — `main` | ~38–42 MB | Russian, English, Ukrainian | Live typing by default or batch mode | Lightweight universal build for three languages and older PCs |
| **Dacton Voice (GigaAM v4)** — `feat/gigaam-v4` | ~250 MB Windows, ~165 MB Linux | Russian + English in one stream | Batch: the whole phrase after stopping, with punctuation and chat mode | Best accuracy and punctuation for RU/EN, chats and long phrases |

Sizes are approximate for ready-to-run builds.

![Dictation indicator with a microphone, live audio level and timer](docs/dictation.gif)

## One-click download

Current release: **[v0.6.0-gigaam-v4 (GigaAM v4)](https://github.com/Kiberbunny/dacton-voice/releases/tag/v0.6.0-gigaam-v4)**. On Windows the EXE is self-contained: `DirectML.dll` is embedded and unpacked on startup. On Wayland, paste the finished transcript with **Ctrl + V**. Run the AppImage after `chmod +x`.

| Platform | x64 | ARM64 |
| --- | --- | --- |
| **Windows 10/11** (`.exe`) | [Download EXE](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-windows-x64.exe) | [Download EXE](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-windows-arm64.exe) |
| **Ubuntu / Debian** (`.deb`) | [Download .deb](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-linux-x64.deb) | [Download .deb](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-linux-arm64.deb) |
| **openSUSE / Fedora** (`.rpm`) | [Download .rpm](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-linux-x64.rpm) | [Download .rpm](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-linux-arm64.rpm) |
| **Arch Linux / CachyOS** (`.pkg.tar.zst`) | [Download .pkg.tar.zst](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-linux-x64.pkg.tar.zst) | [Download .pkg.tar.zst](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-linux-arm64.pkg.tar.zst) |
| **Any Linux** (`AppImage`) | [Download AppImage](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-linux-x64.AppImage) | [Download AppImage](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0-gigaam-v4/dacton-voice-gigaam-v4-linux-arm64.AppImage) |

## First dictation

1. Open Dacton Voice (GigaAM v4). Settings appear on first launch and the embedded GigaAM v4 model is unpacked in the background into the app data folder. Choose your microphone and check the shortcut. The interface is in Russian.
2. Close settings with **Esc** or the close button. The app stays in the system tray.
3. Place the caret where you want the text. Press and release **Ctrl + Shift + Space**. Wait for the microphone and timer, then speak. Keep the same field focused.
4. Press the shortcut again or click the stop button. GigaAM v4 recognizes the whole phrase, adds punctuation and inserts the finished text. The app does not press Enter.

Drag the dots or level meter to move the indicator. The app remembers the position. Click **К курсору** in settings to put it back by the cursor. To cancel, press Esc or right-click the indicator. Text already entered can remain if the editor cannot verify it. On Wayland, use `dacton-voice-gigaam --cancel`.

## Settings

Click the tray icon to reopen settings. Changes apply immediately. Right-click for quick actions and **Выйти** (Quit).

![Dacton Voice (GigaAM v4) settings](docs/panel.png)

| Control | What it does |
| --- | --- |
| Микрофон | Follow the system input or pick a specific device. If a selected device is disconnected, reconnect it or switch back to the system input. |
| Язык | Fixed to **Русский + English (GigaAM v4)**. There is no language selector: the model natively recognizes both languages in one stream. |
| Горячие клавиши | Click the shortcut and press a new combination. Esc cancels and Backspace restores the default. If registration fails, the old shortcut stays active. On Wayland, use the desktop shortcut dialog. |
| Вводить по ходу речи | Off by default: batch mode recognizes and inserts the whole phrase after recording stops. |
| Предлагать копирование | Show a copy prompt when automatic typing fails. Off by default, including after an update. Available on systems with a floating indicator. Click **Скопировать диктовку** to copy or × to dismiss. The prompt closes after copying or after 15 seconds. |
| Запускать при входе в систему | Start at login for your user account. Off by default. Turn it off before moving the app and back on from the new location. |
| Цвет акцента | Select a preset or type a six-digit hex color for the controls and recording indicator. |
| Файлы | Transcribe WAV, MP3, OGG, FLAC and M4A audio files offline to a .txt file. |

## Windows 10 and 11 · x64 and ARM64

Run **dacton-voice-gigaam-v4-windows-x64.exe** (or the ARM64 build). Builds are available for x64 and ARM64. No installation or administrator privileges are required. `DirectML.dll` is embedded in the EXE and unpacked next to it on launch (or into `%LOCALAPPDATA%\Dacton Voice GigaAM\bin` if the executable folder is read-only). Allow desktop apps to use your microphone. Normal dictation leaves the clipboard intact.

GigaAM v4 works in batch mode: after you stop recording, Silero VAD trims silence, the completed phrase is recognized and inserted as a whole. The model adds punctuation, and a filler-word filter removes hesitation sounds such as «э-э», «эм», «мм», `uh`, `um` and `hmm`. In compatible UI Automation fields, including Chromium editors, the app verifies the text before the caret before inserting it. A change of focus, a manual selection or a mismatch stops automatic replacement.

To update, quit from the tray, replace the EXE and launch it again. Keep the same filename and location if you use launch at login.

## Linux · x64 and ARM64

Install downloaded packages with `sudo apt install ./dacton-voice-gigaam-v4-linux-*.deb` (Ubuntu / Debian), `sudo rpm -i ./dacton-voice-gigaam-v4-linux-*.rpm` (openSUSE / Fedora), or `sudo pacman -U ./dacton-voice-gigaam-v4-linux-*.pkg.tar.zst` (Arch Linux / CachyOS). To build from source with the included `packaging/arch/PKGBUILD`, run `cd packaging/arch && makepkg -si`.

After installation, the app appears in the application menu as **Dacton Voice (GigaAM v4)** and can be launched with `dacton-voice-gigaam`. You can also extract an archive and run `./dacton-voice-gigaam`. For settings without a tray icon, run `dacton-voice-gigaam --settings`. The tray uses StatusNotifierItem and session D-Bus. For audio, install the PulseAudio tools (`pactl` and `parec`), PipeWire tools (`pw-dump` and `pw-record`), or ALSA's `arecord`.

**X11.** The app uses XTEST to paste confirmed phrases with Ctrl + V. This replaces the contents of the system clipboard. Use the tray's copy action for editors with a different paste shortcut.

**Wayland.** Install `wl-clipboard`. Click **Назначить…** to assign a shortcut through the GlobalShortcuts portal. If unavailable, bind a desktop shortcut to `dacton-voice-gigaam --toggle` (or the full path to the binary). Press once to record and again to copy the transcript. Paste it with **Ctrl + V**. Without XWayland, recording status uses `notify-send` notifications.

## Privacy and text entry

The microphone opens when you start recording. A session lasts up to about five minutes. The app keeps the latest transcript in memory for up to five minutes for the copy action. It does not archive recordings or transcripts on disk. The GigaAM v4 model is embedded into the executable and unpacked into the app data folder on first launch; the app uses no network. Your editor and clipboard manager may keep their own history.

In compatible Windows fields, the app reads the active text to check the caret and safely revise recent words. Other editors may receive only confirmed phrases. If verification fails, copy the last dictation from the tray and review any text already typed before pasting. A selection can be replaced by the first insertion. Avoid dictating into password fields.

On Windows, the app gives the editor up to 1.2 seconds to reflect its last edit. Recognition continues during that interval. If automatic typing stops, **Без ввода** appears under the meter. If the audio stream fails, the app keeps the text already entered. You can copy the latest transcript from the tray for up to five minutes even if the prompt is off or has already closed.

## Build and test

Install stable Rust. On Windows, install the MSVC build tools and Windows SDK. The repository contains the embedded Silero VAD model. Before building, place GigaAM v4 (`int8` ONNX) files into `models/gigaam-v4/` (`model.int8.onnx` and `vocab.txt`); CI downloads them from `ai-babai/gigaam-v4-onnx` with caching and embeds them via `include_bytes!`. On Linux install `build-essential`, `pkg-config`, `libasound2-dev`, `libdbus-1-dev`, `libx11-dev`, `libxtst-dev` and `libssl-dev`.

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

To build an `.rpm`, install `cargo-generate-rpm` and run `cargo generate-rpm` after building the release binary. For Arch Linux, use the ready-made `.pkg.tar.zst` package or `packaging/arch/PKGBUILD` (build the ready package from the release binary with `sh packaging/linux/arch-pkg.sh target/release/dacton-voice-gigaam x64 dist/dacton-voice-gigaam-v4-linux-x64.pkg.tar.zst`). For ARM64 cross-compilation, install the `aarch64-unknown-linux-gnu` target and a matching linker. See the [test report in Russian](docs/TESTS.md) for tested environments and limitations.

## License

Dacton Voice (GigaAM v4) is released under [GPL-3.0-or-later](LICENSE). Speech recognition uses the **GigaAM v4 (`int8` ONNX, ctc-e2e)** model from [ai-babai/gigaam-v4-onnx](https://huggingface.co/ai-babai/gigaam-v4-onnx), embedded into the executable. ONNX inference uses [transcribe-rs](https://github.com/cjpais/transcribe-rs) and ONNX Runtime. `silero_vad.onnx.gz` (Silero VAD) and the TinyASR VAD parser are embedded as well. See [third-party notices](THIRD-PARTY.txt).
