# Dacton Voice

[![GitHub Release](https://img.shields.io/github/v/release/Kiberbunny/dacton-voice?label=release)](https://github.com/Kiberbunny/dacton-voice/releases)
[![Build Status](https://img.shields.io/github/actions/workflow/status/Kiberbunny/dacton-voice/build.yml?branch=main&label=build)](https://github.com/Kiberbunny/dacton-voice/actions/workflows/build.yml)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
[![Platform: Windows | Linux x64/ARM64](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20x64%2FARM64-informational)](https://github.com/Kiberbunny/dacton-voice/releases)

**English** · [Русский](README.md)

Press **Ctrl + Shift + Space**, speak, then press the shortcut again. Dacton Voice types into the active text field on Windows and Linux. The bundled [TinyASR](https://github.com/dkaraush/tinyasr) model recognizes Russian, English and Ukrainian on your CPU. Dictation works offline.

> The main `main` branch uses TinyASR and supports Russian, English and Ukrainian. The `feat/gigaam-v4` branch uses **GigaAM v4** with Russian and English recognition, punctuation and filler-word filtering.

### Choose a version

| Version | Size | Languages | Input mode | Best for |
| --- | --- | --- | --- | --- |
| **Dacton Voice (TinyASR)** — `main` | ~38–42 MB | Russian, English, Ukrainian | Live typing by default or batch mode | Lightweight universal build for three languages and older PCs |
| **[Dacton Voice (GigaAM v4)](https://github.com/Kiberbunny/dacton-voice/tree/feat/gigaam-v4)** — `feat/gigaam-v4` | ~250 MB Windows, ~165 MB Linux | Russian + English in one stream | Batch: the whole phrase after stopping, with punctuation and chat mode | Best accuracy and punctuation for RU/EN, chats and long phrases |

Sizes are approximate for ready-to-run builds.

![Dictation indicator with a microphone, live audio level and timer](docs/dictation.gif)

## One-click download

Current release: **[v0.6.0 (TinyASR)](https://github.com/Kiberbunny/dacton-voice/releases/tag/v0.6.0)**. On Windows, the EXE runs on its own. On Wayland, paste the finished transcript with **Ctrl + V**. Run the AppImage after `chmod +x`.

| Platform | x64 | ARM64 |
| --- | --- | --- |
| **Windows 10/11** (`.exe`) | [Download EXE](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-windows-x64.exe) | [Download EXE](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-windows-arm64.exe) |
| **Ubuntu / Debian** (`.deb`) | [Download .deb](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-linux-x64.deb) | [Download .deb](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-linux-arm64.deb) |
| **openSUSE / Fedora** (`.rpm`) | [Download .rpm](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-linux-x64.rpm) | [Download .rpm](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-linux-arm64.rpm) |
| **Arch Linux / CachyOS** (`.pkg.tar.zst`) | [Download .pkg.tar.zst](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-linux-x64.pkg.tar.zst) | [Download .pkg.tar.zst](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-linux-arm64.pkg.tar.zst) |
| **Any Linux** (`AppImage`) | [Download AppImage](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-linux-x64.AppImage) | [Download AppImage](https://github.com/Kiberbunny/dacton-voice/releases/download/v0.6.0/dacton-voice-tinyasr-linux-arm64.AppImage) |

## First dictation

1. Open Dacton Voice. Settings appear on first launch. The interface is in Russian. Select your microphone and speech language under **Язык речи**. The default is Russian.
2. Close settings with **Esc** or the close button. The app stays in the system tray.
3. Place the caret where you want the text. Press and release **Ctrl + Shift + Space**. Wait for the microphone and timer, then speak. Keep the same field focused.
4. Press the shortcut again or click the stop button. The app finishes the last words and leaves the text in the field. It does not press Enter.

Drag the dots or level meter to move the indicator. The app remembers the position. Click **К курсору** in settings to put it back by the cursor. To cancel, press Esc or right-click the indicator. Text already entered can remain if the editor cannot verify it. On Wayland, use `dacton-voice --cancel`.

## Settings

Click the tray icon to reopen settings. Changes apply immediately. Right-click for quick actions and **Выйти** (Quit).

![Dacton Voice settings](docs/panel.png)

| Control | What it does |
| --- | --- |
| Микрофон | Follow the system input or pick a specific device. If a selected device is disconnected, reconnect it or switch back to the system input. |
| Язык речи | Choose Russian, English or Ukrainian. |
| Горячие клавиши | Click the shortcut and press a new combination. Esc cancels and Backspace restores the default. If registration fails, the old shortcut stays active. On Wayland, use the desktop shortcut dialog. |
| Вводить по ходу речи | Enter text as you speak or wait until recording stops. |
| Предлагать копирование | Show a copy prompt when automatic typing fails. Off by default, including after an update. Available on systems with a floating indicator. Click **Скопировать диктовку** to copy or × to dismiss. The prompt closes after copying or after 15 seconds. |
| Запускать при входе в систему | Start at login for your user account. Off by default. Turn it off before moving the app and back on from the new location. |
| Цвет акцента | Select a preset or type a six-digit hex color for the controls and recording indicator. |
| Файлы | Transcribe WAV, MP3, OGG, FLAC and M4A audio files offline to a .txt file. |

## Windows 10 and 11 · x64 and ARM64

Run **dacton-voice-tinyasr-windows-x64.exe** or **dacton-voice-tinyasr-windows-arm64.exe**. No installation or administrator privileges are required. Allow desktop apps to use your microphone. Normal dictation leaves the clipboard intact.

In compatible UI Automation fields, including Chromium editors, Dacton Voice verifies the text before the caret and corrects the ending without selecting a word. A change of focus, a manual selection or a mismatch stops automatic replacement.

To update, quit from the tray, replace the EXE and launch it again. Keep the same filename and location if you use launch at login.

## Linux · x64 and ARM64

Install downloaded packages with `sudo apt install ./dacton-voice-tinyasr-linux-*.deb` (Ubuntu / Debian), `sudo rpm -i ./dacton-voice-tinyasr-linux-*.rpm` (openSUSE / Fedora), or `sudo pacman -U ./dacton-voice-tinyasr-linux-*.pkg.tar.zst` (Arch Linux / CachyOS). To build from source with the included `packaging/arch/PKGBUILD`, run `cd packaging/arch && makepkg -si`.

After installation, the app appears in the application menu as **Dacton Voice** and can be launched with `dacton-voice`. You can also extract an archive and run `./dacton-voice`. For settings without a tray icon, run `dacton-voice --settings`. The tray uses StatusNotifierItem and session D-Bus. For audio, install the PulseAudio tools (`pactl` and `parec`), PipeWire tools (`pw-dump` and `pw-record`), or ALSA's `arecord`.

**X11.** The app uses XTEST to paste confirmed phrases with Ctrl + V. This replaces the contents of the system clipboard. Use the tray's copy action for editors with a different paste shortcut.

**Wayland.** Install `wl-clipboard`. Click **Назначить…** to assign a shortcut through the GlobalShortcuts portal. If unavailable, bind a desktop shortcut to `dacton-voice --toggle` (or the full path to the binary). Press once to record and again to copy the transcript. Paste it with **Ctrl + V**. Without XWayland, recording status uses `notify-send` notifications.

## Privacy and text entry

The microphone opens when you start recording. A session lasts up to about five minutes. The app keeps the latest transcript in memory for up to five minutes for the copy action. It does not archive recordings or transcripts on disk. Your editor and clipboard manager may keep their own history.

In compatible Windows fields, the app reads the active text to check the caret and safely revise recent words. Other editors may receive only confirmed phrases. If verification fails, copy the last dictation from the tray and review any text already typed before pasting. A selection can be replaced by the first insertion. Avoid dictating into password fields.

On Windows, the app gives the editor up to 1.2 seconds to reflect its last edit. Recognition continues during that interval. If automatic typing stops, **Без ввода** appears under the meter. If the audio stream fails, the app keeps the text already entered. You can copy the latest transcript from the tray for up to five minutes even if the prompt is off or has already closed.

## Build and test

Install stable Rust. On Windows, install the MSVC build tools and Windows SDK. The repository includes both models. Cargo needs network access to fetch dependencies on the first build.

```sh
cargo build --release --locked
cargo test --release --locked
cargo run --release --example check -- sample.wav en
```

To build a `.deb` package, install `cargo-deb`, build the binary and package it:

```sh
cargo build --release --locked
cargo deb --no-build --locked
```

To build an `.rpm`, install `cargo-generate-rpm` and run `cargo generate-rpm` after building the release binary. For Arch Linux, use the ready-made `.pkg.tar.zst` package or `packaging/arch/PKGBUILD` (build the ready package from the release binary with `sh packaging/linux/arch-pkg.sh target/release/dacton-voice x64 dist/dacton-voice-tinyasr-linux-x64.pkg.tar.zst`). For ARM64 cross-compilation, install the `aarch64-unknown-linux-gnu` target and a matching linker. See the [test report in Russian](docs/TESTS.md) for tested environments and limitations.

## License

Dacton Voice is released under [GPL-3.0-or-later](LICENSE). It includes [TinyASR at revision 39021c5](https://github.com/dkaraush/tinyasr/tree/39021c5372df3d311c9968583c60331e03ab097b), `en-ru-uk.tzf.gz` and `silero_vad.onnx.gz`. See the [upstream model and training data notes](https://github.com/dkaraush/tinyasr/blob/39021c5372df3d311c9968583c60331e03ab097b/README.md) and [third-party notices](THIRD-PARTY.txt).
