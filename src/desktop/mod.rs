mod audio;
mod shortcut;
mod startup;
use shortcut::{Chord, preset};
mod preferences;
mod ui;
#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::{alert, run};
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::run;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::run;

use audio::{Event, Recording};
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

mod menu;
use menu::Menu;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Settings,
    Dismiss,
    ResetPosition,
    Toggle,
    Cancel,
    Hide,
    Key(Chord),
    Capture,
    Microphones,
    SelectMic(usize),
    PrevPage,
    NextPage,
    Login(bool),
    Accent(u32),
    CustomColor,
    Language(usize),
    Live(bool),
    Copy,
    Vpn,
    Telegram,
    Quit,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Hidden,
    Opening,
    Live,
    Busy,
    Notice,
    Copied,
    Manual,
}
impl Mode {
    fn active(self) -> bool {
        matches!(self, Self::Opening | Self::Live | Self::Busy)
    }
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Focus(u64, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum InputMode {
    #[default]
    Append,
    Editable,
    Blocked,
}

trait System {
    fn bind(&mut self, index: Chord) -> bool;
    fn escape(&mut self, on: bool);
    fn focus(&self) -> Focus;
    fn modifiers(&self) -> bool;
    fn begin(&mut self) -> InputMode {
        InputMode::Append
    }
    fn end(&mut self) {}
    fn revise(&mut self, _old: &str, _new: &str) -> Result<(), &'static str> {
        Err("Поле изменилось")
    }
    fn insert(&mut self, text: &str) -> Result<(), &'static str>;
    fn copy(&mut self, text: &str) -> Result<(), &'static str> {
        arboard::Clipboard::new()
            .and_then(|mut c| c.set_text(text))
            .map_err(|_| "Буфер обмена недоступен")
    }
    fn has_strip(&self) -> bool {
        true
    }
    fn wayland(&self) -> bool {
        false
    }
}

fn prefs_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    #[cfg(windows)]
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    #[cfg(target_os = "linux")]
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    #[cfg(target_os = "macos")]
    let dir = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    Some(dir.join("SKVOZA VOICE").join("settings"))
}

fn settings(s: &str) -> (usize, usize, bool) {
    let mut it = s.split_ascii_whitespace();
    let mut next = || {
        it.next()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|v| *v < 3)
            .unwrap_or(0)
    };
    (next(), next(), it.next() != Some("0"))
}

fn option<'a>(data: &'a str, name: &str) -> Option<&'a str> {
    data.lines()
        .skip(1)
        .find_map(|s| s.strip_prefix(name))
        .filter(|s| s.len() <= 4096)
}
fn custom_key(data: &str) -> Option<Chord> {
    let mut fields = option(data, "chord ")?.split_ascii_whitespace();
    let chord = Chord {
        mods: fields.next()?.parse().ok()?,
        key: fields.next()?.parse().ok()?,
    };
    chord.valid().then_some(chord)
}
fn read_source(data: &str) -> audio::Source {
    audio::Source {
        id: option(data, "source ").unwrap_or_default().into(),
        name: option(data, "name ").unwrap_or_default().into(),
    }
}
fn read_accent(data: &str) -> u32 {
    option(data, "accent ")
        .filter(|s| s.len() == 6)
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .unwrap_or(preferences::MINT)
}
type Position = (i32, i32);
fn stored_position(s: &str) -> Option<Position> {
    let mut fields = s.lines().next()?.split_ascii_whitespace().skip(3);
    let read = |s: &str| {
        s.parse::<i32>()
            .ok()
            .filter(|v| (-1_000_000..=1_000_000).contains(v))
    };
    Some((read(fields.next()?)?, read(fields.next()?)?))
}
fn load_settings(path: &std::path::Path) -> (String, bool) {
    if let Ok(data) = std::fs::read_to_string(path) {
        return (data, false);
    }
    let legacy = path
        .parent()
        .and_then(std::path::Path::parent)
        .and_then(|root| std::fs::read_to_string(root.join("Govori").join("settings")).ok());
    (legacy.unwrap_or_default(), true)
}

struct Drag {
    origin: Position,
    start: Position,
    threshold: i32,
    moved: bool,
    action: Option<Action>,
}
struct App {
    pinned: Option<Position>,
    drag: Option<Drag>,
    meter: ui::Meter,
    prefs: preferences::Panel,
    mode: Mode,
    lang: usize,
    key: Chord,
    accent: u32,
    login: bool,
    source: audio::Source,
    sources: Vec<audio::Source>,
    fetching: Option<std::sync::mpsc::Receiver<Vec<audio::Source>>>,
    bound: bool,
    live: bool,
    wayland: bool,
    portal_label: Option<String>,
    #[cfg(target_os = "linux")]
    configure_portal: bool,
    has_strip: bool,
    escape: bool,
    recording: Option<Recording>,
    anchor: Focus,
    changed_focus: bool,
    started_wait: Instant,
    last_text: String,
    last_time: Instant,
    pending: bool,
    draft: String,
    confirmed: String,
    written: String,
    input: InputMode,
    last_write: Option<Instant>,
    status: String,
    expires: Option<Instant>,
    dirty: bool,
    quit: bool,
    hover: Option<Action>,
}
impl App {
    fn new(os: &mut impl System) -> Self {
        let (data, first) = prefs_path()
            .as_deref()
            .map(load_settings)
            .unwrap_or_default();
        let (lang, legacy, live) = settings(data.lines().next().unwrap_or_default());
        let wayland = os.wayland();
        let key = custom_key(&data).unwrap_or_else(|| preset(legacy));
        let bound = !wayland && os.bind(key);
        let t = Instant::now();
        let _ = std::thread::Builder::new()
            .stack_size(12 * 1024 * 1024)
            .spawn(|| {
                let _ = skvoza_voice::models();
            });
        let mut app = Self {
            pinned: stored_position(&data),
            drag: None,
            meter: ui::Meter::new(t),
            prefs: Default::default(),
            mode: Mode::Hidden,
            lang,
            key,
            accent: read_accent(&data),
            source: read_source(&data),
            sources: vec![],
            fetching: None,
            login: startup::current(),
            bound,
            live,
            wayland,
            portal_label: None,
            #[cfg(target_os = "linux")]
            configure_portal: false,
            has_strip: os.has_strip(),
            escape: false,
            recording: None,
            anchor: Focus::default(),
            changed_focus: false,
            started_wait: t,
            last_text: String::new(),
            last_time: t,
            pending: false,
            draft: String::new(),
            confirmed: String::new(),
            written: String::new(),
            input: InputMode::Append,
            last_write: None,
            status: String::new(),
            expires: None,
            dirty: true,
            quit: false,
            hover: None,
        };
        if first || (!wayland && !bound) {
            app.show_preferences();
            if first {
                app.save();
            }
        }
        app
    }
    fn show_preferences(&mut self) {
        self.prefs.show();
        self.login = startup::current();
        self.refresh_sources();
    }
    fn refresh_sources(&mut self) {
        if cfg!(test) || self.fetching.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.fetching = Some(rx);
        let _ = std::thread::Builder::new()
            .name("input-devices".into())
            .spawn(move || {
                let _ = tx.send(audio::sources());
            });
    }
    fn collect_sources(&mut self) {
        if let Some(rx) = &self.fetching {
            match rx.try_recv() {
                Ok(list) => {
                    if self.sources != list {
                        self.sources = list;
                        self.prefs.sources_changed(&self.sources, &self.source.id);
                    }
                    self.dirty = true;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {}
            }
            self.fetching = None;
            self.dirty = true;
        }
    }
    fn config(&self) -> String {
        let legacy = (0..3).find(|&n| preset(n) == self.key).unwrap_or(0);
        let xy = self
            .pinned
            .map(|(x, y)| format!(" {x} {y}"))
            .unwrap_or_default();
        let mut data = format!(
            "{} {} {}{}\nchord {} {}\naccent {:06X}\n",
            self.lang, legacy, self.live as u8, xy, self.key.mods, self.key.key, self.accent
        );
        if !self.source.id.is_empty() {
            data.push_str(&format!(
                "source {}\nname {}\n",
                self.source.id.replace(['\n', '\r'], ""),
                self.source.name.replace(['\n', '\r'], " ")
            ));
        }
        data
    }
    fn save(&mut self) {
        self.status.clear();
        if let Some(p) = prefs_path()
            && std::fs::create_dir_all(p.parent().unwrap())
                .and_then(|_| std::fs::write(p, self.config()))
                .is_err()
        {
            if self.mode.active() {
                self.status = "Не удалось сохранить положение индикатора".into();
            } else {
                self.message("Не удалось сохранить настройки", false);
            }
        }
    }
    fn mode(&mut self, m: Mode) {
        if !matches!(m, Mode::Live | Mode::Opening) {
            self.drag = None;
        }
        if matches!(m, Mode::Opening | Mode::Live | Mode::Busy) {
            self.meter = ui::Meter::new(Instant::now());
        }
        self.mode = m;
        self.dirty = true;
        self.hover = None;
        self.expires = None;
    }
    // Coordinates come from the native desktop, including negative positions on other monitors.
    // An ordinary click is resolved on release, so a drag can never finish dictation.
    fn press(&mut self, origin: Position, start: Position, x: f32, y: f32, scale: f32) {
        let action = ui::hit(self, x, y);
        if matches!(self.mode, Mode::Opening | Mode::Live) || action.is_some() {
            self.drag = Some(Drag {
                origin,
                start,
                action,
                moved: false,
                threshold: (4. * scale).round() as i32,
            });
        }
    }
    fn motion(&mut self, screen: Position) {
        let Some(d) = &mut self.drag else { return };
        let dx = screen.0 - d.start.0;
        let dy = screen.1 - d.start.1;
        d.moved |= dx.abs().max(dy.abs()) >= d.threshold;
        if d.moved && matches!(self.mode, Mode::Opening | Mode::Live) {
            self.pinned = Some((d.origin.0 + dx, d.origin.1 + dy));
            self.dirty = true;
        }
    }
    fn release(&mut self, x: f32, y: f32) -> Option<Action> {
        let d = self.drag.take()?;
        if d.moved {
            if matches!(self.mode, Mode::Opening | Mode::Live) {
                self.save();
            }
            None
        } else {
            d.action
                .filter(|&action| ui::hit(self, x, y) == Some(action))
        }
    }
    fn point(&mut self, x: f32, y: f32) {
        let over = ui::hit(self, x, y);
        if self.hover != over {
            self.hover = over;
            self.dirty = true;
        }
    }
    fn message(&mut self, text: &str, manual: bool) {
        self.mode(if manual { Mode::Manual } else { Mode::Notice });
        self.status = text.into();
        self.expires =
            Some(Instant::now() + Duration::from_millis(if manual { 6000 } else { 2800 }));
    }
    fn copied(&mut self) {
        self.mode(Mode::Copied);
        self.status = if self.wayland {
            "Скопировано · Ctrl + V".into()
        } else {
            "Скопировано".into()
        };
        self.expires = Some(Instant::now() + Duration::from_millis(1100));
    }
    fn stop(&mut self, os: &mut impl System) {
        self.recording = None;
        self.pending = false;
        self.draft.clear();
        self.confirmed.clear();
        self.written.clear();
        self.last_write = None;
        self.input = InputMode::Append;
        os.end();
        if self.escape {
            os.escape(false);
            self.escape = false;
        }
    }
    fn safe(&self, os: &impl System) -> bool {
        self.anchor.0 != 0 && !self.changed_focus && os.focus() == self.anchor
    }
    fn retract(&mut self, os: &mut impl System) {
        // Never send blind Backspace or Ctrl+Z. The adapter checks the range again.
        if self.input == InputMode::Editable
            && !self.written.is_empty()
            && self.safe(os)
            && !os.modifiers()
        {
            let _ = os.revise(&self.written, "");
        }
    }
    fn act(&mut self, a: Action, os: &mut impl System) {
        use Action::*;
        self.dirty = true;
        match a {
            Settings if !self.mode.active() => {
                self.show_preferences();
            }
            Dismiss => self.prefs.close(),
            ResetPosition if !self.mode.active() => {
                self.pinned = None;
                self.save();
            }
            Quit | Cancel | Hide => {
                if self.mode == Mode::Copied || a == Cancel {
                    self.status.clear();
                }
                if self.pending {
                    self.last_text.clear();
                }
                if self.mode.active() {
                    self.retract(os);
                }
                self.stop(os);
                self.mode(Mode::Hidden);
                self.quit = a == Quit;
            }
            Toggle if self.mode == Mode::Busy => {}
            Toggle if self.recording.is_some() => {
                self.recording.as_ref().unwrap().finish();
                self.mode(Mode::Busy);
            }
            Toggle => {
                self.prefs.close();
                self.anchor = os.focus();
                self.changed_focus = false;
                self.status.clear();

                if !self.wayland && self.anchor.0 != 0 {
                    self.input = os.begin();
                    if self.input == InputMode::Blocked {
                        self.stop(os);
                        self.message("Выберите доступное поле ввода", false);
                        return;
                    }
                }
                match Recording::spawn(self.lang, self.source.id.clone()) {
                    Ok(r) => {
                        self.recording = Some(r);
                        self.mode(Mode::Opening);
                        if !self.wayland {
                            os.escape(true);
                            self.escape = true;
                        }
                    }
                    Err(e) => {
                        self.stop(os);
                        self.message(&e, false);
                    }
                }
            }
            Copy if !self.mode.active() && !self.last_text.is_empty() => {
                match os.copy(&self.last_text) {
                    Ok(()) => self.copied(),
                    Err(e) => self.message(e, true),
                }
            }
            Language(k) if k < 3 && !self.mode.active() => {
                self.lang = k;
                self.save();
            }
            Microphones if !self.mode.active() => {
                if self.prefs.open_mics(&self.sources, &self.source.id) {
                    self.refresh_sources();
                }
            }
            SelectMic(i) if !self.mode.active() => {
                if let Some(selected) = self.sources.get(i) {
                    self.source = selected.clone();
                    self.save();
                }
            }
            Login(enable) if !self.mode.active() => {
                self.status.clear();
                match startup::set(enable) {
                    Ok(on) => self.login = on,
                    Err(error) => {
                        self.login = startup::current();
                        self.status = error.into();
                    }
                }
            }
            Accent(value) if !self.mode.active() && value <= 0xffffff => {
                self.accent = value;
                self.save();
            }
            Key(k) if !self.mode.active() && !self.wayland => {
                self.prefs.stop_capture();
                self.status.clear();
                if !k.valid() {
                    self.status = "Добавьте Ctrl, Shift или Alt либо выберите F-клавишу".into();
                    return;
                }
                if self.bound && self.key == k {
                    return;
                }
                if os.bind(k) {
                    self.bound = true;
                    self.key = k;
                    self.save();
                } else {
                    self.status = "Сочетание занято или недоступно. Выберите другое".into();
                }
            }
            Live(on) if !self.mode.active() => {
                self.live = on;
                self.save();
            }
            Vpn | Telegram if !menu::open_link(a) => {
                self.message("Не удалось открыть браузер", false)
            }
            _ => {}
        }
    }
    fn stream(&mut self, os: &mut impl System) {
        if !self.live
            || self.wayland
            || self.mode != Mode::Live
            || self.changed_focus
            || self
                .last_write
                .is_some_and(|t| t.elapsed() < Duration::from_millis(145))
        {
            return;
        }
        let next = if self.input == InputMode::Editable {
            &self.draft
        } else {
            &self.confirmed
        };
        if next.is_empty() || next == &self.written || os.modifiers() || !self.safe(os) {
            return;
        }
        match update(os, self.input, &self.written, next) {
            Ok(()) => {
                self.written.clone_from(next);
                self.last_write = Some(Instant::now());
            }
            Err(_) => self.changed_focus = true,
        }
    }
    fn tick(&mut self, os: &mut impl System) {
        self.collect_sources();
        if self.last_time.elapsed() > Duration::from_secs(300) && !self.last_text.is_empty() {
            self.last_text.clear();
            self.dirty = true;
        }
        if self.expires.is_some_and(|t| Instant::now() >= t) {
            self.act(Action::Hide, os);
        }
        if !self.mode.active() {
            return;
        }
        if !self.changed_focus && os.focus() != self.anchor {
            self.changed_focus = true;
        }
        while let Some(rec) = self.recording.as_ref() {
            let event = match rec.rx.try_recv() {
                Ok(e) => e,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => Event::Complete(Err("Запись прервана".into())),
            };
            self.dirty = true;
            match event {
                Event::Ready if self.mode == Mode::Opening => self.mode(Mode::Live),
                Event::Ready => {}
                Event::Level(rms) => self.meter.sample(rms, Instant::now()),
                Event::Preview(t, c) => {
                    self.draft = t;
                    self.confirmed = c;
                }
                Event::Complete(result) => {
                    self.recording = None;
                    match result {
                        Ok(t) if !t.is_empty() => {
                            self.mode(Mode::Busy);
                            self.last_time = Instant::now();
                            self.started_wait = self.last_time;
                            self.last_text = t;
                            self.pending = true;
                        }
                        failure => {
                            self.retract(os);
                            self.stop(os);
                            self.message(
                                &failure.err().unwrap_or_else(|| "Речь не распознана".into()),
                                false,
                            );
                        }
                    }
                }
            }
        }
        if self.mode.active() && self.has_strip {
            self.meter.advance(Instant::now());
            self.dirty = true;
        }
        if !self.pending {
            self.stream(os);
            return;
        }
        if self.wayland {
            let outcome = os.copy(&self.last_text);
            self.stop(os);
            match outcome {
                Ok(()) => self.copied(),
                Err(e) => self.message(e, true),
            }
            return;
        }
        if self
            .last_write
            .is_some_and(|t| t.elapsed() < Duration::from_millis(145))
        {
            return;
        }
        let outcome = if !self.safe(os) {
            Err("Поле изменилось")
        } else if os.modifiers() {
            if self.started_wait.elapsed() < Duration::from_secs(2) {
                return;
            }
            Err("Зажаты клавиши")
        } else {
            update(os, self.input, &self.written, &self.last_text)
        };
        self.stop(os);
        match outcome {
            Ok(()) => self.mode(Mode::Hidden),
            Err(e) => self.message(e, true),
        }
    }
}

#[cfg(any(windows, target_os = "macos", test))]
fn common_bytes(old: &str, new: &str) -> usize {
    old.chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

fn update(
    os: &mut impl System,
    mode: InputMode,
    written: &str,
    next: &str,
) -> Result<(), &'static str> {
    if mode == InputMode::Editable {
        return os.revise(written, next);
    }
    let rest = next.strip_prefix(written).ok_or("Текст изменился")?;
    if rest.is_empty() {
        return Ok(());
    }
    os.insert(rest)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    pub(super) struct Mock {
        focus: u64,
        keys: bool,
        typed: String,
    }
    impl System for Mock {
        fn bind(&mut self, _: Chord) -> bool {
            true
        }
        fn escape(&mut self, _: bool) {}
        fn focus(&self) -> Focus {
            Focus(self.focus, 1)
        }
        fn modifiers(&self) -> bool {
            self.keys
        }
        fn revise(&mut self, old: &str, new: &str) -> Result<(), &'static str> {
            if let Some(prefix) = self.typed.strip_suffix(old) {
                self.typed = format!("{prefix}{new}");
                Ok(())
            } else {
                Err("Поле изменилось")
            }
        }
        fn insert(&mut self, t: &str) -> Result<(), &'static str> {
            self.typed += t;
            Ok(())
        }
    }
    fn pending() -> (App, Mock) {
        let mut os = Mock {
            focus: 7,
            ..Default::default()
        };
        let mut app = App::new(&mut os);
        app.anchor = os.focus();
        app.mode(Mode::Busy);
        app.pending = true;
        app.last_text = "Привет".into();
        (app, os)
    }
    #[test]
    fn focus_switch_blocks_insertion() {
        let (mut a, mut os) = pending();
        os.focus = 8;
        a.tick(&mut os);
        assert!(os.typed.is_empty());
        assert_eq!(a.mode, Mode::Manual);
    }
    #[test]
    fn modifiers_release_and_no_duplicate() {
        let (mut a, mut os) = pending();
        os.keys = true;
        a.tick(&mut os);
        assert!(os.typed.is_empty());
        os.keys = false;
        a.tick(&mut os);
        a.tick(&mut os);
        assert_eq!(os.typed, "Привет");
    }
    #[test]
    fn cancel_blocks_pending() {
        let (mut a, mut os) = pending();
        a.act(Action::Cancel, &mut os);
        a.tick(&mut os);
        assert!(os.typed.is_empty());
        assert!(a.last_text.is_empty());
    }
    #[test]
    fn recovery_expires() {
        let (mut a, mut os) = pending();
        a.tick(&mut os);
        assert_eq!(a.last_text, "Привет");
        a.last_time -= Duration::from_secs(301);
        a.tick(&mut os);
        assert!(a.last_text.is_empty());
    }
    #[test]
    fn temporary_focus_loss_is_sticky() {
        let (mut a, mut os) = pending();
        a.pending = false;
        os.focus = 8;
        a.tick(&mut os);
        os.focus = 7;
        a.pending = true;
        a.tick(&mut os);
        assert!(os.typed.is_empty());
        assert_eq!(a.mode, Mode::Manual);
    }
    #[test]
    fn edits_are_live_and_only_verified_text_changes() {
        let (mut a, mut os) = pending();
        a.pending = false;
        a.mode(Mode::Live);
        a.input = InputMode::Editable;
        a.draft = "Пре".into();
        os.typed = "До · ".into();
        a.tick(&mut os);
        assert_eq!(os.typed, "До · Пре");
        a.draft = "Привет".into();
        a.last_write = None;
        a.tick(&mut os);
        assert_eq!(os.typed, "До · Привет");
        os.typed.push('!');
        a.act(Action::Cancel, &mut os);
        assert_eq!(os.typed, "До · Привет!");
    }
    #[test]
    fn unicode_prefix_and_shorter_final() {
        assert_eq!(common_bytes("Ёж 🦔 Кот", "Ёж 🦔 К"), "Ёж 🦔 К".len());
        let (mut a, mut os) = pending();
        a.input = InputMode::Editable;
        a.written = "Привет всем".into();
        os.typed = a.written.clone();
        a.tick(&mut os);
        assert_eq!(os.typed, "Привет");
    }
    #[test]
    fn append_only_is_monotonic_and_keeps_final_punctuation() {
        let (mut a, mut os) = pending();
        a.pending = false;
        a.mode(Mode::Live);
        a.draft = "Превет, ми".into();
        a.tick(&mut os);
        assert!(os.typed.is_empty());
        a.confirmed = "Привет,".into();
        a.tick(&mut os);
        assert_eq!(os.typed, "Привет,");
        a.last_text = "Привет, мир!".into();
        a.pending = true;
        a.last_write = None;
        a.tick(&mut os);
        assert_eq!(os.typed, "Привет, мир!");
        assert_eq!(a.mode, Mode::Hidden);
    }
    #[test]
    fn menu_and_default_settings() {
        let mut os = Mock::default();
        let mut a = App::new(&mut os);
        assert!(a.live && a.lang == 0 && a.key == preset(0) && a.mode == Mode::Hidden);
        assert!(matches!(
            a.menu().first(),
            Some(Menu::Item(_, Action::Settings, _))
        ));
        a.act(Action::Language(1), &mut os);
        a.act(Action::Key(preset(2)), &mut os);
        a.act(Action::Live(false), &mut os);
        assert!(a.lang == 1 && a.key == preset(2) && !a.live);
        a.mode(Mode::Live);
        a.act(Action::Language(0), &mut os);
        assert_eq!(a.lang, 1);
        assert!(!super::menu::open_link(Action::Cancel));
    }
    #[test]
    fn position_settings() {
        assert_eq!(stored_position("2 0 1 -2740 208"), Some((-2740, 208)));
        for data in ["0 1 1", "1 0 1 ?", "0 0 0 2147483647 99"] {
            assert_eq!(stored_position(data), None);
        }
    }
    #[test]
    fn drag_preserves_recording_and_position() {
        let mut os = Mock::default();
        let mut a = App::new(&mut os);
        a.mode(Mode::Live);
        a.press((65, 66), (101, 86), 36., 20., 1.);
        a.motion((103, 86));
        assert_eq!(a.pinned, None);
        assert_eq!(a.release(36., 20.), Some(Action::Toggle));
        a.press((65, 66), (101, 86), 36., 20., 1.);
        a.motion((-99, 137));
        assert_eq!(a.release(36., 20.), None);
        a.act(Action::Cancel, &mut os);
        assert_eq!(a.pinned, Some((-135, 117)));
        a.act(Action::ResetPosition, &mut os);
        assert!(a.pinned.is_none());
    }
    #[test]
    fn custom_settings_roundtrip() {
        let mut os = Mock::default();
        let mut a = App::new(&mut os);
        a.act(Action::Key(Chord { mods: 3, key: 81 }), &mut os);
        a.act(Action::Accent(0x20ccaa), &mut os);
        a.source = audio::Source {
            id: "wasapi:device-01".into(),
            name: "Внешний микрофон USB".into(),
        };
        a.pinned = Some((-8, 212));
        let data = a.config();
        assert_eq!(stored_position(&data), a.pinned);
        assert_eq!(read_accent(&data), a.accent);
        assert_eq!(read_source(&data), a.source);
        assert_eq!(custom_key(&data), Some(a.key));
        assert_eq!(custom_key("0 1 1\nchord 0 65"), None);
        assert_eq!(read_accent("0 1 1\naccent XXXXXX"), preferences::MINT);
        assert_eq!(read_source("0 1 1").id, "");
    }
    #[test]
    fn invalid_settings() {
        assert_eq!(settings("2 999"), (2, 0, true));
        assert_eq!(settings("-1 ?"), (0, 0, true));
        assert_eq!(settings("1 2 0"), (1, 2, false));
    }
}
